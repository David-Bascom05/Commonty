// Dictation (docs/design/dictation.md, The app): an app of its own with a
// left sidebar: Record, Meetings, Notes and Selected text (rewrite.js). Record is the main page (record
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
import { rewritePage } from "./rewrite.js";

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
  ["dictationSelected", "Selected text", "pen"],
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

// why nothing was recorded stays up only until something is, or the speech model that was missing is here; what went wrong with a
// recording that ended is told as any other error, for the next one does not mend it
let refused = null;
export function refuse(e) { allowed(); refused = toast(e, "error"); }
export function allowed() { refused?.then((close) => close?.()); refused = null; }

export async function startRecording(modeKey) {
  const m = modes.find((x) => x.key === modeKey) ?? modes[0];
  if (m.start) await m.start();
  else await ask({ do: "start", mode: m.key });
  allowed();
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
    const tell = recording ? fail : refuse;
    try {
      if (!recording) await startRecording(mode);
      else { await stopRecording(); redraw(); }
    } catch (e) { tell(e); }
    button.disabled = false;
    paint();
  };
  const problem = el("c-notice", { tone: "warn", hidden: true });
  // the engine could not recognise a recording, which is kept in memory until it is tried again, thrown away, or Commonty locks
  const again = el("c-button", { label: "Try again", size: "small", variant: "secondary", onclick: async () => {
    again.disabled = true;
    try { const r = await ask({ do: "retry" }); if (r?.text) toast("Saved"); redraw(); } catch (e) { fail(e); }
    again.disabled = false;
    told();
  } });
  const drop = el("c-button", { label: "Throw away", size: "small", variant: "quiet", onclick: async () => {
    try { await ask({ do: "dropKept" }); } catch (e) { fail(e); }
    told();
  } });
  const failed = el("div", { className: "dic-tools", hidden: true }, again, drop);
  const live = el("p", { className: "dic-heard", role: "status", ariaLive: "polite", hidden: true });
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
      const text = s.notice ?? (s.kept ? "A recording could not be written down. It is kept until Commonty locks" : s.hotkey && s.hotkey !== "on" ? s.hotkey : "");
      put(problem, "text", text);
      problem.hidden = !text;
      failed.hidden = !s.kept;
      if (kept !== undefined && s.said !== kept) more();
      kept = s.said;
    } catch { /* locked meanwhile: the page goes */ }
  };
  const bar = el("div", { className: "dic-bar" }, pick, button, time, live, problem, failed, note);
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
    const tell = recording ? fail : refuse;
    try { if (!recording) await startRecording(mode.value); else await stopRecording(); } catch (e) { tell(e); }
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
  let drawn = "", rows = new Map(), asking = false, deaf = false;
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
      const need = (await ask({ do: "models" })).models.filter((m) => !m.ready && (!m.instead || m.got != null || m.paused)).sort((a, b) => Number(b.required) - Number(a.required));
      const hears = !need.some((m) => m.required);
      if (deaf && hears) allowed();
      deaf = !hears;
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

// the dictations being put right, each by its id: a list loaded again keeps their rows, with what is typed there
const righting = new Map();

// Always write this for that? Asked once a dictation was put right (core/voice/src/learn.rs says what is worth it); only a yes teaches
function learning(id, p, gone) {
  const line = el("div", { className: "dic-tools dic-learn" });
  const said = (text, ...buttons) => line.replaceChildren(el("span", { className: "dic-meta", role: "status", text }), ...buttons);
  const button = (label, variant, action, then) => {
    const b = el("c-button", { label, size: "small", variant, onclick: async () => {
      b.disabled = true;
      try { await ask(action); then(); } catch (e) { fail(e); b.disabled = false; }
    } });
    return b;
  };
  const done = () => { line.remove(); gone(); };
  const pair = { heard: p.heard, written: p.written };
  said(`Always write “${p.written}” for “${p.heard}”?${p.everyday ? " It will change every time you say it" : ""}`,
    button("Always", "secondary", { do: "learn", id, ...pair }, () => said(`“${p.written}” is learnt`,
      button("Undo", "quiet", { do: "unlearn", heard: p.heard }, done), el("c-button", { label: "Done", size: "small", variant: "quiet", onclick: done }))),
    button("No", "quiet", { do: "dontLearn", ...pair }, done));
  return line;
}

function historyRow(r) {
  const say = el("span", { className: "dic-say", text: r.text });
  const words = el("div", { className: "dic-text" }, say,
    el("span", { className: "dic-meta", text: [when(r.at), r.app, r.lang].filter(Boolean).join(" · ") }));
  const correct = () => {
    const text = el("textarea", { className: "dic-edit dic-right", value: r.text, ariaLabel: "Text", spellcheck: true }); // its spelling is checked: c-field's is not
    const close = () => { righting.delete(r.id); form.replaceWith(say); pen.disabled = false; };
    const save = el("c-button", { label: "Save", size: "small", onclick: async () => {
      if (text.value.trim() === r.text.trim()) return close();
      save.disabled = true;
      try {
        const now = await ask({ do: "correct", id: r.id, text: text.value });
        say.textContent = r.text = now.record.text;
        close();
        const lines = now.ask.map((p) => learning(r.id, p, () => { if (!words.querySelector(".dic-learn")) righting.delete(r.id); }));
        words.append(...lines);
        if (lines.length) righting.set(r.id, row);
      } catch (e) { fail(e); }
      save.disabled = false;
    } });
    const form = el("div", { className: "dic-righting" }, text,
      el("div", { className: "dic-tools" }, save, el("c-button", { label: "Cancel", size: "small", variant: "quiet", onclick: close })));
    for (const l of words.querySelectorAll(".dic-learn")) l.remove();
    say.replaceWith(form);
    pen.disabled = true;
    righting.set(r.id, row);
    text.focus();
  };
  const pen = el("c-iconbutton", { icon: "pen", label: "Correct", size: "small", onclick: correct });
  const row = el("div", { className: "dic-row" }, words, pen,
    el("c-iconbutton", { icon: "copy", label: "Copy", size: "small", onclick: () => copy(r.text) }),
    el("c-iconbutton", { icon: "note", label: "Save as a note", size: "small", onclick: () => saveNote(r) }),
    el("c-iconbutton", { icon: "trash", label: "Delete", size: "small", onclick: async () => { try { await ask({ do: "deleteHistory", id: r.id }); righting.delete(r.id); row.remove(); } catch (e) { fail(e); } } }));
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
    righting.clear();
    const list = el("div", { className: "dic-list" });
    let asked = 0;
    const query = el("c-search", { label: "Search what you said", wait: 120, oninput: () => load() });
    const load = async () => {
      const mine = ++asked;
      try {
        const { records } = await ask({ do: "history", query: query.value.trim() });
        // an earlier question's answer that came late is not this one's
        if (mine !== asked) return;
        const at = document.activeElement;
        list.replaceChildren(...(records.length ? records.map((r) => righting.get(r.id) ?? historyRow(r)) : [nothing(query.value ? "Nothing found" : "What you dictate shows up here")]));
        if (list.contains(at)) at.focus();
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

export const dictationSelected = {
  frame: "app",
  service: "Dictation",
  settings: "dictationSettings",
  search: false,
  render: () => el("div", { className: "dic-page" }, sidebar("dictationSelected"), el("main", { className: "dic-main" }, rewritePage())),
};

export const screens = { dictation, dictationMeetings, dictationNotes, dictationSelected };
