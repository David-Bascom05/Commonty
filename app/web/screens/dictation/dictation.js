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
import { invoke, go, fail, toast, when, status } from "../../app.js";
import { mineOn } from "../../apps.js";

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
// what is being recorded now, here or by the hotkey, and who wants to know
let recording = null;
const watchers = new Set();
const changed = () => { for (const f of watchers) f(); };

export async function startRecording(modeKey) {
  const m = modes.find((x) => x.key === modeKey) ?? modes[0];
  if (m.start) await m.start(); else await ask({ do: "start", mode: m.key });
  recording = { at: Date.now(), mode: m.key };
  changed();
}

export async function stopRecording() {
  const m = modes.find((x) => x.key === recording?.mode) ?? modes[0];
  try {
    const r = m.stop ? await m.stop() : await ask({ do: "stop" });
    if (r?.text) toast("Saved");
    return r;
  } finally {
    recording = null;
    changed();
  }
}

function recordBar(redraw) {
  let mode = modes[0].key;
  const pick = el("div", { className: "dic-modes", role: "tablist" });
  const button = el("button", { type: "button", className: "dic-rec", ariaLabel: "Record" }, icon("mic", 34));
  const time = el("span", { className: "dic-time", text: "" });
  const hint = el("p", { className: "dic-hint", text: modes[0].hint });
  const paint = () => {
    pick.replaceChildren(...modes.map((m) => el("button", { type: "button", role: "tab", ariaSelected: String(m.key === mode),
      className: `dic-mode${m.key === mode ? " on" : ""}`, disabled: !!recording, text: m.label,
      onclick: () => { mode = m.key; hint.textContent = m.hint; paint(); } })));
    button.classList.toggle("live", !!recording);
    button.ariaLabel = recording ? "Stop" : "Record";
    time.textContent = recording ? clock((Date.now() - recording.at) / 1000) : "";
    note.hidden = !(recording && recording.mode === "meeting");
  };
  button.onclick = async () => {
    try {
      if (!recording) await startRecording(mode);
      else { await stopRecording(); redraw(); }
    } catch (e) { fail(e); }
    paint();
  };
  const note = el("input", { className: "dic-search", placeholder: "Your own note, at this moment", ariaLabel: "A note", maxLength: 2000,
    onkeydown: async (e) => { if (e.key === "Enter" && note.value.trim() && recording) { try { await ask({ do: "note", text: note.value }); note.value = ""; } catch (x) { fail(x); } } } });
  const problem = el("p", { className: "dic-hint dic-problem", role: "status", hidden: true });
  // the engine stopped answering and the recording is kept in memory: one more try
  const again = el("button", { type: "button", className: "dic-new", text: "Try again", hidden: true,
    onclick: async () => { again.disabled = true; try { const r = await ask({ do: "retry" }); if (r?.text) toast("Saved"); redraw(); } catch (e) { fail(e); } again.disabled = false; told(); } });
  // the words as they are said: asked for while a dictation is recorded, a moment behind the voice
  const live = el("p", { className: "dic-heard", role: "status", ariaLive: "polite", hidden: true });
  const hear = async () => {
    if (!recording || recording.mode !== "dictate") { live.hidden = true; return; }
    try {
      const r = await ask({ do: "level" });
      live.textContent = r.heard ?? "";
      live.hidden = !r.heard;
    } catch { /* not shown now */ }
  };
  const bar = el("div", { className: "dic-bar" }, pick, button, time, live, hint, problem, again, note);
  const told = async () => {
    try {
      const s = await ask({ do: "status" });
      // the shortcut's own state, or what last went wrong with a recording it started
      const text = s.notice ?? (s.hotkey && s.hotkey !== "on" && s.hotkey !== "" ? s.hotkey : "");
      problem.textContent = text;
      problem.hidden = !text;
      again.hidden = !s.kept;
    } catch { /* the page is not shown now */ }
  };
  watchers.add(paint);
  const poll = setInterval(() => { if (!bar.isConnected) { clearInterval(poll); clearInterval(tell); clearInterval(hearing); watchers.delete(paint); } else paint(); }, 500);
  const tell = setInterval(told, 2000);
  const hearing = setInterval(hear, 700);
  told();
  paint();
  return bar;
}

// The recorder bar inside the app's one window, on every screen: shown while recording
// (by the button or by the shortcut) and, when the person keeps it, always. The
// person's choice of showing it is this device's, kept in the page only.
const KEEP = "commonty-dictation-bar";
const keeps = () => { try { return localStorage.getItem(KEEP) === "on"; } catch { return false; } };
export function keepBar(on) { try { localStorage.setItem(KEEP, on ? "on" : "off"); } catch { /* the page's own convenience */ } changed(); }

function floatingBar() {
  const dot = el("span", { className: "dic-fdot" });
  const clockEl = el("span", { className: "dic-ftime", text: "0:00" });
  const meter = el("span", { className: "dic-fmeter" }, el("span", { className: "dic-flevel" }));
  const modeSel = el("select", { className: "dic-fmode", ariaLabel: "Mode" }, ...modes.map((m) => el("option", { value: m.key, text: m.label })));
  const go1 = el("button", { type: "button", className: "dic-fgo", text: "Record" });
  const open = el("button", { type: "button", className: "dic-fopen", ariaLabel: "Open Dictation", onclick: () => go("dictation") }, icon("mic", 16));
  const hide = el("button", { type: "button", className: "dic-fhide", ariaLabel: "Hide the recorder", onclick: () => keepBar(false) }, icon("x", 12));
  const heardEl = el("span", { className: "dic-fheard", ariaLive: "polite" });
  const bar = el("div", { className: "dic-float", role: "group", ariaLabel: "Recorder", hidden: true }, dot, clockEl, meter, heardEl, modeSel, go1, open, hide);
  go1.onclick = async () => { try { if (!recording) await startRecording(modeSel.value); else await stopRecording(); } catch (e) { fail(e); } paint(); };
  const paint = () => {
    const on = !!status?.unlocked && !!status?.apps?.includes("dictation") && mineOn("dictation");
    bar.hidden = !on || !(recording || keeps());
    bar.classList.toggle("live", !!recording);
    go1.textContent = recording ? "Stop" : "Record";
    modeSel.disabled = !!recording;
    clockEl.textContent = recording ? clock((Date.now() - recording.at) / 1000) : "0:00";
  };
  watchers.add(paint);
  // the shortcut can start a recording the window did not: the device is asked, each second, while it is shown
  const sync = async () => {
    if (!status?.unlocked || !status?.apps?.includes("dictation") || !mineOn("dictation")) return;
    try {
      const r = await ask({ do: "level" });
      if (r.recording === null || r.recording === undefined) { if (recording) { recording = null; changed(); } }
      else if (!recording) { recording = { at: Date.now() - r.recording * 1000, mode: "dictate" }; changed(); }
      bar.querySelector(".dic-flevel").style.width = `${Math.round(Math.min(1, (r.level ?? 0) * 3) * 100)}%`;
      // the last words said, beside the meter
      bar.querySelector(".dic-fheard").textContent = (r.heard ?? "").split(/\s+/).slice(-6).join(" ");
    } catch { /* locked or not yet there */ }
  };
  setInterval(() => { paint(); if (!bar.hidden) sync(); }, 1000);
  setInterval(paint, 250);
  document.body.append(bar);
  paint();
}
// after every module is evaluated (app.js, which owns `status`, imports this one)
if (typeof document !== "undefined") setTimeout(floatingBar, 0);

// the models this device needs, downloaded once (each file hash-checked as it arrives)
const size = (n) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${(n / 1e6).toFixed(n < 1e7 ? 1 : 0)} MB`);
function bar(got, all) {
  const fill = el("span", { className: "dic-fill" });
  fill.style.width = `${Math.min(100, Math.round((got / all) * 100))}%`;
  return el("span", { className: "dic-progress", role: "progressbar", ariaValueMin: "0", ariaValueMax: "100", ariaValueNow: String(Math.round((got / all) * 100)) }, fill);
}

function modelsCard(redraw) {
  const card = el("div", { className: "dic-models" });
  let timer = null;
  const paint = async () => {
    try {
      const { models } = await ask({ do: "models" });
      const need = models.filter((m) => !m.ready);
      if (!need.length) { clearInterval(timer); card.replaceChildren(); redraw?.(); return; }
      const going = need.some((m) => m.got !== null && m.got !== undefined);
      // bytes in so far, of all that is still to come: what is on the disk of a download that was stopped counts
      const have = (m) => (m.got !== null && m.got !== undefined ? m.got : m.kept);
      const total = need.reduce((a, m) => a + m.size, 0);
      const in_ = need.reduce((a, m) => a + have(m), 0);
      const start = async (m) => { try { await ask({ do: "download", role: m.role }); clearInterval(timer); timer = setInterval(paint, 1000); paint(); } catch (e) { fail(e); } };
      const pause = async () => { try { await ask({ do: "pause" }); setTimeout(paint, 400); } catch (e) { fail(e); } };
      card.replaceChildren(
        el("p", { className: "dic-hint", text: "Dictation needs a speech model on this device before it can hear you. It is downloaded once: it is kept on this computer, checked as it arrives, and never fetched or checked again. You can pause, and carry on later, even after closing Commonty." }),
        ...need.sort((a, b) => Number(b.required) - Number(a.required)).map((m) => {
          const active = m.got !== null && m.got !== undefined;
          return el("div", { className: "dic-model" },
            el("span", { className: "dic-name", text: `${m.name} · ${size(m.size)} · from ${m.from}${m.required ? "" : " · optional"}` }),
            m.note ? el("span", { className: "dic-meta", text: m.note }) : null,
            have(m) > 0 ? bar(have(m), m.size) : null,
            have(m) > 0 ? el("span", { className: "dic-meta", text: `${size(have(m))} of ${size(m.size)}${m.paused ? " · paused" : ""}` }) : null,
            active
              ? el("button", { type: "button", className: "dic-new", text: "Pause", onclick: pause })
              : el("button", { type: "button", className: "dic-new", text: m.paused ? "Resume" : "Download", disabled: going, onclick: () => start(m) }));
        }),
        going || in_ > 0 ? el("p", { className: "dic-hint", text: `${size(in_)} of ${size(total)} so far${going ? "" : " (paused)"}` }) : null);
    } catch (e) { fail(e); }
  };
  paint();
  card.leave = () => clearInterval(timer);
  return card;
}

function keepToggle() {
  const box = el("input", { type: "checkbox", id: "dic-keep-bar", checked: keeps(), onchange: () => keepBar(box.checked) });
  return el("label", { className: "dic-hint dic-keep", htmlFor: "dic-keep-bar" }, box, " Show the recorder bar on every screen");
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
        el("div", { className: "dic-column" }, el("h1", { className: "dic-title", text: "Record" }), modelsCard(), recordBar(draw), keepToggle(), query, list)));
      load();
    };
    draw();
    loadState().catch(fail);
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
        // what is typed is saved as it is typed (the device keeps it on this disk at once, even locked)
        let timer = null;
        let saving = Promise.resolve();
        const status = el("span", { className: "dic-meta", text: "" });
        const save = () => {
          clearTimeout(timer);
          saving = saving.then(async () => {
            try {
              const r = await ask({ do: "put", entry: { ...e, title: name.value, text: text.value } });
              open = r.entry;
              Object.assign(e, r.entry);
              status.textContent = "Saved";
            } catch (x) { status.textContent = ""; fail(x); }
          });
          return saving;
        };
        const later = () => { status.textContent = "Typing…"; clearTimeout(timer); timer = setTimeout(save, 800); };
        name.addEventListener("input", later);
        text.addEventListener("input", later);
        return el("div", { className: "dic-doc" },
          el("div", { className: "dic-tools" },
            el("button", { type: "button", className: "dic-crumb", onclick: async () => { await save(); open = null; load(); } }, icon("back", 16), title),
            el("span", { className: "grow" }),
            el("button", { type: "button", className: "dic-icon", ariaLabel: "Copy", onclick: () => navigator.clipboard?.writeText(text.value).then(() => toast("Copied")).catch(fail) }, icon("copy", 16)),
            el("button", { type: "button", className: "dic-icon", ariaLabel: "Delete", onclick: () => confirmPopup({ title: "Delete this?", text: "It is gone from every device.", yes: "Delete",
              onyes: async () => { try { clearTimeout(timer); await saving; await ask({ do: "remove", id: e.id }); open = null; load(); } catch (x) { fail(x); throw x; } } }) }, icon("trash", 16)),
            status),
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
