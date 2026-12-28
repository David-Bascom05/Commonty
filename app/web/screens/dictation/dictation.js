// Dictation (docs/design/dictation.md, The app): an app of its own with a
// left sidebar: Record, Meetings and Notes. Record is the main page (record
// first, then what was said); Meetings and Notes are the library, a small file
// system of saved texts, sorted and searched at once. Its settings are its own
// page (settings.js), opened from the person menu. Everything is text: no audio
// is shown, kept or played here. The record bar takes modes by name, so another
// feature (the Live Translator) adds its own with `addMode`.
"use strict";

import { el, icon } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { invoke, go, fail, toast, when, status } from "../../app.js";
import { mineOn } from "../../apps.js";

const ask = (action) => invoke("dictation", { action });

// the modes the record bar offers; others register here (name, label, how it starts and stops)
const modes = [
  { key: "dictate", label: "Dictate" },
  { key: "meeting", label: "Meeting" },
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

// a link to a place inside the app: a page of the sidebar, a folder, a text
const place = (className, onclick, ...children) => el("a", { href: "#", className, onclick: (e) => { e.preventDefault(); onclick(); } }, ...children);
// a part is built again when it is told something, so it is told only what is new: a press or the focus is not lost
const put = (part, name, value) => { if (part[name] !== value) part[name] = value; };
// `fn` again and again while `node` is on the page
function every(node, ms, fn, gone) {
  const timer = setInterval(() => { if (node.isConnected) fn(); else { clearInterval(timer); gone?.(); } }, ms);
}
const copy = (text) => navigator.clipboard?.writeText(text).then(() => toast("Copied")).catch(fail);

function sidebar(here) {
  return el("nav", { className: "dic-side", ariaLabel: "Dictation" },
    ...SIDE.map(([screen, label, ic]) => place(`dic-nav${screen === here ? " on" : ""}`, () => go(screen), icon(ic, 18), label)));
}

const clock = (s) => `${Math.floor(s / 60)}:${String(Math.floor(s % 60)).padStart(2, "0")}`;

// what is being recorded now, here or by the shortcut, and who wants to know
let recording = null;
const watchers = new Set();
const changed = () => { for (const f of watchers) f(); };
const since = () => clock((Date.now() - recording.at) / 1000);

export async function startRecording(modeKey) {
  const m = modes.find((x) => x.key === modeKey) ?? modes[0];
  if (m.start) await m.start();
  else {
    const { askOthers } = await ask({ do: "start", mode: m.key }) ?? {};
    // nothing is recorded yet: the question comes once, before another device hears anything
    if (askOthers) return mayHear(askOthers, () => startRecording(modeKey));
  }
  recording = { at: Date.now(), mode: m.key };
  changed();
}

// this device has no speech model and `name`, another of the person's, has: may it hear them? A yes is
// for every device of theirs, later ones too, and the question says so. Closed without a yes is a no; Dictation
// settings change it
function mayHear(name, then) {
  let yes = false;
  confirmPopup({ title: "Let your other devices hear you?", yes: "Allow", danger: false,
    text: `This device has no speech model yet. What you say goes straight to ${name} and comes back as text. Nothing is kept there. This allows all your own devices, also ones you add later.`,
    onyes: async () => { try { await ask({ do: "others", on: true }); yes = true; await then(); } catch (e) { fail(e); throw e; } },
    onclose: () => { if (!yes) ask({ do: "others", on: false }).catch(fail); } });
}

// the other device that heard a recording, said once where it comes back ({ name, at } or nothing)
let saidAt = 0;
function savedBy(by) {
  if (by) saidAt = by.at;
  toast(by ? `Saved. Heard by ${by.name}` : "Saved");
}

export async function stopRecording() {
  const m = modes.find((x) => x.key === recording?.mode) ?? modes[0];
  try {
    const r = m.stop ? await m.stop() : await ask({ do: "stop" });
    if (r?.text) savedBy(r.heardBy);
    return r;
  } finally {
    recording = null;
    changed();
  }
}

// Record: the big button, the mode, and the words as they are said. `more`: something was kept, by whatever started its recording
function recordBar(redraw, more) {
  let kept;
  let mode = modes[0].key;
  const pick = el("c-tabs", { className: "dic-modes", ariaLabel: "Mode", tabs: modes.map(({ key, label }) => ({ key, label })), active: mode, onchange: (e) => { mode = e.detail; } });
  const button = el("button", { type: "button", className: "dic-rec", ariaLabel: "Record" }, icon("mic", 34)); // the one large round button, which the kit has not
  const time = el("span", { className: "dic-time" });
  const note = el("c-field", { className: "dic-note", label: "Your own note, at this moment", placeholder: "Your own note, at this moment", bare: true, maxlength: 2000, hidden: true,
    onkeydown: async (e) => {
      if (e.key !== "Enter" || !note.value.trim() || !recording) return;
      try { await ask({ do: "note", text: note.value }); note.value = ""; } catch (x) { fail(x); }
    } });
  const paint = () => {
    pick.hidden = !!recording;
    button.classList.toggle("live", !!recording);
    button.ariaLabel = recording ? "Stop" : "Record";
    time.textContent = recording ? since() : "";
    note.hidden = recording?.mode !== "meeting";
  };
  button.onclick = async () => {
    button.disabled = true;
    try {
      if (!recording) await startRecording(mode);
      else { await stopRecording(); redraw(); }
    } catch (e) { fail(e); }
    button.disabled = false;
    paint();
  };
  const problem = el("c-notice", { tone: "warn", hidden: true });
  // the engine could not recognise the recording, which is kept in memory: one more try
  const again = el("c-button", { label: "Try again", size: "small", variant: "secondary", hidden: true, onclick: async () => {
    again.disabled = true;
    try { const r = await ask({ do: "retry" }); if (r?.text) savedBy(r.heardBy); redraw(); } catch (e) { fail(e); }
    again.disabled = false;
    told();
  } });
  const live = el("p", { className: "dic-heard", role: "status", ariaLive: "polite", hidden: true });
  const by = el("p", { className: "dic-meta dic-by", role: "status", hidden: true });
  const hear = async () => {
    if (recording?.mode !== "dictate") { live.hidden = true; return; }
    try {
      const { heard } = await ask({ do: "level" });
      put(live, "textContent", heard ?? "");
      live.hidden = !heard;
    } catch { /* locked meanwhile: the page goes */ }
  };
  const told = async () => {
    try {
      const s = await ask({ do: "status" });
      // the shortcut's own state, or what last went wrong with a recording it started
      const text = s.notice ?? (s.hotkey && s.hotkey !== "on" ? s.hotkey : "");
      put(problem, "text", text);
      problem.hidden = !text;
      again.hidden = !s.kept;
      if (kept !== undefined && s.said !== kept) more();
      kept = s.said;
      by.hidden = !s.heardBy;
      put(by, "textContent", s.heardBy ? `Heard by ${s.heardBy.name}` : "");
    } catch { /* locked meanwhile: the page goes */ }
  };
  const bar = el("div", { className: "dic-bar" }, pick, button, time, live, by, problem, again, note);
  watchers.add(paint);
  every(bar, 500, paint, () => watchers.delete(paint));
  every(bar, 2000, told);
  every(bar, 700, hear);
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
  const time = el("span", { className: "dic-ftime", text: "0:00" });
  const level = el("span", { className: "dic-flevel" });
  const heard = el("span", { className: "dic-fheard" });
  const mode = el("c-select", { label: "Mode", bare: true, size: "small", value: modes[0].key, options: modes.map((m) => ({ value: m.key, label: m.label })) });
  const act = el("c-button", { label: "Record", size: "small", onclick: async () => {
    act.disabled = true;
    try { if (!recording) await startRecording(mode.value); else await stopRecording(); } catch (e) { fail(e); }
    act.disabled = false;
    paint();
  } });
  const hide = el("c-iconbutton", { icon: "x", label: "Hide the recorder", size: "small", onclick: () => keepBar(false) });
  const bar = el("div", { className: "dic-float c-dark", role: "group", ariaLabel: "Recorder", hidden: true },
    el("span", { className: "dic-fdot" }), time, el("span", { className: "dic-fmeter" }, level), heard, mode, act,
    el("c-iconbutton", { icon: "mic", label: "Open Dictation", size: "small", onclick: () => go("dictation") }), hide);
  const on = () => !!status?.unlocked && !!status?.apps?.includes("dictation") && mineOn("dictation");
  const paint = () => {
    bar.hidden = !on() || !(recording || keeps());
    bar.classList.toggle("live", !!recording);
    put(act, "label", recording ? "Stop" : "Record");
    mode.hidden = hide.hidden = !!recording;
    put(time, "textContent", recording ? since() : "0:00");
  };
  watchers.add(paint);
  // the shortcut can start a recording the window did not, so the device is asked while the window is in view
  const sync = async () => {
    if (document.hidden || !on()) return;
    try {
      const r = await ask({ do: "level" });
      // what is spoken into a message has its own button there
      if (r.talk || r.recording === null || r.recording === undefined) { if (recording) { recording = null; changed(); } }
      else if (!recording) { recording = { at: Date.now() - r.recording * 1000, mode: "dictate" }; changed(); }
      // one the shortcut started, which this window did not end itself
      if (r.heardBy && r.heardBy.at > saidAt) {
        if (Date.now() / 1000 - r.heardBy.at < 10) toast(`Heard by ${r.heardBy.name}`);
        saidAt = r.heardBy.at;
      }
      level.style.width = `${Math.round(Math.min(1, (r.level ?? 0) * 3) * 100)}%`;
      // the last words said, beside the meter
      put(heard, "textContent", (r.heard ?? "").split(/\s+/).slice(-6).join(" "));
    } catch { /* locked, or not yet there */ }
  };
  setInterval(() => { paint(); sync(); }, 1000);
  document.body.append(bar);
  paint();
}
// after every module is evaluated (app.js, which owns `status`, imports this one)
if (typeof document !== "undefined") setTimeout(floatingBar, 0);

// the models this device needs, downloaded once (each file hash-checked as it arrives)
const size = (n) => (n >= 1e9 ? `${(n / 1e9).toFixed(1)} GB` : `${(n / 1e6).toFixed(n < 1e7 ? 1 : 0)} MB`);

function modelsCard() {
  const card = el("div", { className: "dic-models" });
  // what is drawn: built again only when a model starts, stops or is there, not as its bytes come in
  let drawn = "", rows = new Map(), asking = false;
  const row = (m, going) => {
    const active = m.got !== null && m.got !== undefined;
    const fill = el("span", { className: "dic-fill" });
    const track = el("span", { className: "dic-progress", role: "progressbar", ariaLabel: m.name, ariaValueMin: "0", ariaValueMax: "100" }, fill);
    const said = el("span", { className: "dic-meta" });
    rows.set(m.role, (now) => {
      const have = now.got ?? now.kept ?? 0, part = Math.min(100, Math.round((have / now.size) * 100));
      track.hidden = said.hidden = !have;
      fill.style.width = `${part}%`;
      track.ariaValueNow = String(part);
      said.textContent = `${size(have)} of ${size(now.size)}${now.paused ? " · paused" : ""}`;
    });
    const act = el("c-button", { label: active ? "Pause" : m.paused ? "Resume" : "Download", size: "small", variant: active ? "secondary" : "primary", disabled: !active && going, onclick: async () => {
      act.disabled = true;
      try { await ask(active ? { do: "pause" } : { do: "download", role: m.role }); } catch (e) { fail(e); act.disabled = false; }
      paint();
    } });
    return el("div", { className: "dic-model" },
      el("span", { className: "dic-name", text: `${m.name} · ${size(m.size)} · from ${m.from}${m.required ? "" : " · optional"}` }), act,
      m.note ? el("span", { className: "dic-meta wide", text: m.note }) : null, track, said);
  };
  const paint = async () => {
    if (asking) return;
    asking = true;
    try {
      const need = (await ask({ do: "models" })).models.filter((m) => !m.ready).sort((a, b) => Number(b.required) - Number(a.required));
      const going = need.some((m) => m.got !== null && m.got !== undefined);
      const is = JSON.stringify(need.map((m) => [m.role, m.got !== null && m.got !== undefined, !!m.paused]));
      if (is !== drawn) {
        drawn = is;
        rows = new Map();
        card.replaceChildren(...(need.some((m) => m.required) ? [el("p", { className: "dic-hint", text: "Dictation needs a speech model on this device before it can hear you." })] : []),
          ...need.map((m) => row(m, going)));
      }
      for (const m of need) rows.get(m.role)(m);
    } catch (e) { if (!drawn) fail(e); } finally { asking = false; }
  };
  paint();
  every(card, 1000, paint);
  return card;
}

function historyRow(r) {
  const row = el("div", { className: "dic-row" },
    el("div", { className: "dic-text" }, el("span", { className: "dic-say", text: r.text }),
      el("span", { className: "dic-meta", text: [when(r.at), r.app, r.lang].filter(Boolean).join(" · ") })),
    el("c-iconbutton", { icon: "copy", label: "Copy", size: "small", onclick: () => copy(r.text) }),
    el("c-iconbutton", { icon: "note", label: "Save as a note", size: "small", onclick: () => saveNote(r) }),
    el("c-iconbutton", { icon: "trash", label: "Delete", size: "small", onclick: async () => { try { await ask({ do: "deleteHistory", id: r.id }); row.remove(); } catch (e) { fail(e); } } }));
  return row;
}

async function saveNote(r) {
  try {
    await ask({ do: "put", entry: { id: newId(), kind: "dictation", folder: "", title: r.text.slice(0, 60), text: r.text, created: 0, edited: 0 } });
    toast("Saved to Notes");
  } catch (e) { fail(e); }
}

const nothing = (title) => el("c-empty", { quiet: true, title });

export const dictation = {
  frame: "app",
  service: "Dictation",
  settings: "dictationSettings",
  search: false,
  render() {
    const list = el("div", { className: "dic-list" });
    let asked = 0;
    const query = el("c-search", { label: "Search what you said", wait: 120, oninput: () => load() });
    const load = async () => {
      const mine = ++asked;
      try {
        const { records } = await ask({ do: "history", query: query.value.trim() });
        // an earlier question's answer that came late is not this one's
        if (mine !== asked) return;
        list.replaceChildren(...(records.length ? records.map(historyRow) : [nothing(query.value ? "Nothing found" : "What you dictate shows up here")]));
      } catch (e) { fail(e); }
    };
    const recorder = el("div", {});
    const again = () => { recorder.replaceChildren(recordBar(again, load)); load(); };
    again();
    return el("div", { className: "dic-page" }, sidebar("dictation"), el("main", { className: "dic-main" }, el("div", { className: "dic-column" },
      el("h1", { className: "dic-title", text: "Record" }), modelsCard(), recorder,
      el("c-check", { className: "dic-keep", label: "Show the recorder on every screen", checked: keeps(), onchange: (e) => keepBar(e.detail) }),
      query, list)));
  },
  leave() { if (recording) toast("Still recording", ""); },
};

// one text: what is typed is saved as it is typed (the device keeps it on this disk at once, even locked)
function editor(e, title, close) {
  let timer = null, saving = Promise.resolve(true);
  const said = el("span", { className: "dic-meta", role: "status" });
  const name = el("c-field", { className: "dic-name-edit", label: "Title", placeholder: "Title", bare: true, maxlength: 200, value: e.title });
  const text = el("textarea", { className: "dic-edit", value: e.text, ariaLabel: "Text", spellcheck: true }); // a page to write on, its spelling checked: c-field's is not
  const save = () => {
    clearTimeout(timer);
    timer = null;
    saving = saving.then(async () => {
      try {
        const r = await ask({ do: "put", entry: { ...e, title: name.value, text: text.value } });
        Object.assign(e, r.entry);
        said.textContent = timer ? "Saving…" : "Saved";
        return true;
      } catch (x) { said.textContent = "Not saved"; fail(x); return false; }
    });
    return saving;
  };
  const later = () => { said.textContent = "Saving…"; clearTimeout(timer); timer = setTimeout(save, 400); };
  name.addEventListener("input", later);
  text.addEventListener("input", later);
  const remove = () => confirmPopup({ title: "Delete this?", text: "It is gone from every device.", yes: "Delete", onyes: async () => {
    try { clearTimeout(timer); await saving; await ask({ do: "remove", id: e.id }); close(); } catch (x) { fail(x); throw x; }
  } });
  return el("div", { className: "dic-doc" },
    el("div", { className: "dic-tools" },
      // a text that could not be saved stays open: it is nowhere else
      el("c-button", { label: title, icon: "back", size: "small", variant: "quiet", onclick: async () => { if (timer === null ? await saving : await save()) close(); } }),
      el("span", { className: "grow" }), said,
      el("c-iconbutton", { icon: "copy", label: "Copy", size: "small", onclick: () => copy(text.value) }),
      el("c-iconbutton", { icon: "trash", label: "Delete", size: "small", onclick: remove })),
    name, text);
}

// Meetings and Notes: the library as a small file system
function library(here, title, kinds, empty) {
  return {
    frame: "app",
    service: "Dictation",
    settings: "dictationSettings",
    search: false,
    render() {
      let folder = "", sort = "newest", asked = 0;
      const body = el("div", { className: "dic-column" });
      const crumbs = el("div", { className: "dic-crumbs" });
      const list = el("div", { className: "dic-list" });
      const query = el("c-search", { label: `Search ${title.toLowerCase()}`, wait: 120, oninput: () => load() });
      const sorter = el("c-select", { label: "Sort", bare: true, size: "small", value: sort, onchange: (e) => { sort = e.detail; load(); },
        options: [["newest", "Newest"], ["oldest", "Oldest"], ["edited", "Last edited"], ["title", "Title"]].map(([value, label]) => ({ value, label })) });
      const into = (to) => { folder = to; load(); };
      const open = (e) => body.replaceChildren(editor(e, title, showList));
      const showList = () => {
        body.replaceChildren(el("h1", { className: "dic-title", text: title }),
          el("div", { className: "dic-tools" }, query, sorter, el("c-button", { label: "New note", icon: "plus", size: "small",
            onclick: () => open({ id: newId(), kind: kinds.includes("meeting") ? "meeting" : "dictation", folder, title: "", text: "", created: 0, edited: 0 }) })),
          crumbs, list);
        load();
      };
      const load = async () => {
        const mine = ++asked, q = query.value.trim();
        try {
          const r = await ask({ do: "library", folder, sort, query: q, kinds });
          if (mine !== asked) return;
          const parts = folder.split("/").filter(Boolean);
          crumbs.hidden = !parts.length || !!q;
          crumbs.replaceChildren(place("dic-crumb", () => into(""), title),
            ...parts.map((p, i) => place("dic-crumb", () => into(parts.slice(0, i + 1).join("/")), p)));
          const rows = [
            // typed in a meeting that a lock or a crash cut off: kept as a meeting when opened
            ...(r.left ?? []).map((n) => place("dic-file", async () => { try { open((await ask({ do: "keepNotes", id: n.id })).entry); } catch (e) { fail(e); } }, icon("note", 18),
              el("span", { className: "dic-name", text: "Your notes of a meeting that was not saved" }), el("span", { className: "dic-meta", text: when(n.at) }))),
            ...(r.folders ?? []).map((f) => place("dic-file", () => into(folder ? `${folder}/${f}` : f), icon("folder", 18), el("span", { className: "dic-name", text: f }))),
            ...r.entries.map((e) => place("dic-file", () => open(e), icon(e.kind === "meeting" ? "film" : "note", 18),
              el("span", { className: "dic-name", text: e.title || "Untitled" }), el("span", { className: "dic-meta", text: when(e.edited) }))),
          ];
          list.replaceChildren(...(rows.length ? rows : [nothing(q ? "Nothing found" : empty)]));
        } catch (e) { fail(e); }
      };
      showList();
      return el("div", { className: "dic-page" }, sidebar(here), el("main", { className: "dic-main" }, body));
    },
  };
}

export const dictationMeetings = library("dictationMeetings", "Meetings", ["meeting"], "Meetings you record show up here");
export const dictationNotes = library("dictationNotes", "Notes", ["dictation", "transcript"], "Texts you save show up here");

export const screens = { dictation, dictationMeetings, dictationNotes };
