// Dictation's own settings page (docs/design/dictation.md, The app), opened from
// the person menu, with a way back to Dictation: what is the account's (clean-up,
// how long dictations are kept, the apps' modes, the
// vocabulary) and what is this device's (the shortcuts, the language, helping the
// member's other devices). The account's choices are kept in its own storage, the
// same on every device.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";
import { appSettings, section, block, toggle, select } from "../appsettings.js";

const ask = (action) => invoke("dictation", { action });

const field = (label, more) => el("c-field", { className: "dic-setting", label, bare: true, ...more });

const KEEP = [["off", "Not kept"], ["day", "A day"], ["week", "A week"], ["month", "A month"], ["year", "A year"], ["forever", "Forever"]];
const MODES = [["clean", "Clean up"], ["raw", "As heard"], ["code", "Code (never a new line)"]];
// how a text is written, each told by the same sentence
const TONES = [["full", "Full sentences"], ["relaxed", "No full stop at the end"], ["small", "Small letters, no full stop at the end"]];
const TONED = { full: "See you at five. Bring the book.", relaxed: "See you at five. Bring the book", small: "see you at five. bring the book" };
const LANGS = [["", "Detect"], ["en", "English"], ["zh", "Chinese"], ["es", "Spanish"], ["fr", "French"], ["de", "German"], ["ja", "Japanese"], ["ko", "Korean"], ["pt", "Portuguese"], ["ru", "Russian"], ["it", "Italian"],
  // not in Qwen3-ASR: recognised by Whisper
  ["he", "Hebrew (Whisper)"], ["uk", "Ukrainian (Whisper)"], ["bn", "Bengali (Whisper)"], ["ur", "Urdu (Whisper)"], ["sw", "Swahili (Whisper)"], ["ta", "Tamil (Whisper)"]];

export const dictationSettings = appSettings({ app: "dictation", label: "Dictation", load: async () => {
  const s = await ask({ do: "state" });
  const a = s.account;
  const d = s.device;
  const v = s.vocabulary;
  // each save sends the whole: one after the other, or an earlier one that
  // ends last takes the newer choice back
  let last = Promise.resolve();
  const save = (what) => { last = last.then(() => ask(what)).catch(fail); return last; };
  const saveAccount = (change) => { Object.assign(a, change); save({ do: "setAccount", account: a }); };
  const saveDevice = (change) => { Object.assign(d, change); save({ do: "setDevice", device: d }); };
  const saveVocab = () => save({ do: "setVocabulary", vocabulary: v });
  const now = () => Math.floor(Date.now() / 1000);

  // is the shortcut held, and if not why (the page asks again while it is open)
  const keyNote = el("c-notice", { hidden: true });
  const secretRow = el("c-row", { icon: "lock", hidden: true, title: "Passwords", meta: "This system does not tell Commonty which fields are for passwords: what you say into one is kept like anything else" });
  // where the desktop lets no app set a shortcut (GNOME before 48), one is added to the person's own there; where it gives one only to
  // an app it has a file of (KDE, an AppImage), the file is made
  const keyRow = el("c-row", { icon: "mic", title: "Shortcut", meta: "Hold to talk, or tap to start and stop",
    end: field("Shortcut", { value: d.hotkey, maxlength: 60, onchange: (e) => saveDevice({ hotkey: e.target.value.trim() }) }) });
  // the second shortcut, only where there is one (X11, Windows)
  const commandRow = el("c-row", { icon: "text", title: "Command shortcut", hidden: true, meta: "Hold it and say what to do with the text selected in any app: shorter, fix the grammar, as a list, as an email",
    end: field("Command shortcut", { value: d.command_hotkey, maxlength: 60, onchange: (e) => saveDevice({ command_hotkey: e.target.value.trim() }) }) });
  const commandNote = el("c-notice", { hidden: true });
  const KEY_NAMES = { Scroll_Lock: "Scroll Lock" };
  const name = (k) => KEY_NAMES[k] ?? k;
  const ownRow = el("div", { className: "dic-own", hidden: true });
  let drawn;
  const drawOwn = (own) => {
    const now = JSON.stringify(own ?? null);
    if (now === drawn) return;
    drawn = now;
    keyRow.hidden = !!own?.keys;
    ownRow.hidden = !own;
    if (!own) return;
    const change = async (button, action) => {
      button.disabled = true;
      try { await ask(action); await tellKey(); } catch (e) { fail(e); }
      button.disabled = false;
    };
    if (!own.keys) {
      const set = el("c-button", { label: "Set up the shortcut", size: "small", hidden: own.works, onclick: () => change(set, { do: "setShortcut" }) });
      const remove = el("c-button", { label: "Remove", size: "small", variant: "secondary", hidden: !own.set, onclick: () => change(remove, { do: "dropShortcut" }) });
      ownRow.replaceChildren(el("c-row", { icon: "mic", title: own.works ? "Shortcut set up" : "Set up the shortcut",
        meta: `${own.works ? "A small file in your home folder tells" : "Puts a small file into your home folder that tells"} your desktop about Commonty: ${own.file}`, end: el("span", { className: "dic-fix" }, set, remove) }));
      return;
    }
    if (own.key) {
      const remove = el("c-button", { label: "Remove", size: "small", variant: "secondary", onclick: () => change(remove, { do: "dropShortcut" }) });
      const of = "command", rest = own.keys.filter((k) => k !== own.key);
      const pick = el("c-select", { bare: true, size: "small", label: "Key for selected text", value: rest[0], options: rest.map((k) => ({ value: k, label: name(k) })) });
      const second = own.command
        ? el("c-button", { label: "Remove", size: "small", variant: "secondary", onclick: () => change(second, { do: "dropShortcut", of }) })
        : el("c-button", { label: "Set up", size: "small", onclick: () => change(second, { do: "setShortcut", key: pick.value, of }) });
      const selectedRow = el("c-row", { icon: "text", title: own.command ? `Selected text: ${name(own.command)}` : "Shortcut for selected text",
        meta: own.command ? `Select text in any app, press ${name(own.command)} and say what to do with it. Commonty shows the answer; press ${name(own.command)} in the text again to put it there`
          : "Choose a key and press Set up; then select text in any app, press the key and say what to do with it", end: el("span", { className: "dic-fix" }, own.command ? null : pick, second) });
      ownRow.replaceChildren(el("c-row", { icon: "mic", title: `Shortcut: ${name(own.key)}`, meta: "Hold to talk. Or press to start, and press again or stop talking for three seconds to stop. Stay in the window and press no keys until it has written", end: remove }), selectedRow);
      return;
    }
    const pick = el("c-select", { bare: true, size: "small", label: "Key", value: own.keys[0], options: own.keys.map((k) => ({ value: k, label: name(k) })) });
    const set = el("c-button", { label: "Set up the shortcut", size: "small", onclick: () => change(set, { do: "setShortcut", key: pick.value }) });
    ownRow.replaceChildren(el("c-row", { icon: "mic", title: "Shortcut", meta: "Added to your own shortcuts in GNOME. Your other apps no longer get this key", end: el("span", { className: "dic-fix" }, pick, set) }));
  };
  const tellKey = async () => {
    try {
      const { hotkey, trigger, own, command, secretUnknown } = await ask({ do: "status" });
      secretRow.hidden = !secretUnknown;
      drawOwn(own);
      commandRow.hidden = !command;
      commandNote.hidden = !command || command === "on";
      if (!commandNote.hidden && commandNote.text !== command) commandNote.update({ tone: "warn", text: command });
      // a shortcut the desktop gave (Wayland: the person may have changed it in the desktop's own dialog) is shown as it is
      const text = hotkey && hotkey !== "on" ? hotkey : trigger ? `Your desktop set the shortcut as ${trigger}.` : "";
      keyNote.hidden = !text;
      // a shortcut the desktop gave is news, not a problem
      if (keyNote.text !== text) keyNote.update({ tone: hotkey && hotkey !== "on" ? "warn" : "ok", text });
    } catch { /* not shown now */ }
  };
  // the two small speech models, one in the place of the other: a choice only where one of them is what hears
  const modelRow = el("c-row", { icon: "mic", title: "Speech model", hidden: true });
  let modelDrawn = "";
  const tellModel = async () => {
    try {
      const two = (await ask({ do: "models" })).models.filter((m) => m.instead);
      const now = two.find((m) => m.hears), comes = two.find((m) => m.got != null);
      modelRow.hidden = !now;
      const is = JSON.stringify(two.map((m) => [m.role, m.hears, m.got]));
      if (!now || is === modelDrawn) return;
      modelDrawn = is;
      modelRow.update({ meta: comes ? `Downloading ${comes.name}: ${Math.round((comes.got / comes.size) * 100)}%` : `${now.name}: ${now.note}`,
        end: select("Speech model", two.map((m) => [m.role, m.role === "base" ? "Faster, more mistakes" : "More exact"]), (comes ?? now).role, async (role) => {
          try { await ask({ do: "download", role }); } catch (e) { fail(e); }
          modelDrawn = "";
          tellModel();
        }) });
    } catch { /* not shown now */ }
  };
  const tell = () => { tellKey(); tellModel(); };
  tell();
  const keyTimer = setInterval(() => { if (!keyNote.isConnected) clearInterval(keyTimer); else tell(); }, 3000);
  const words = el("div", { className: "card rows" });
  const drawWords = () => {
    words.replaceChildren(
      ...v.words.filter((w) => !w.deleted).map((w) => el("c-row", { icon: "label", title: w.text,
        action: "Remove", onclick: () => { w.deleted = true; w.edited = now(); saveVocab(); drawWords(); } })),
      ...v.corrections.filter((c) => !c.deleted).map((c) => el("c-row", { icon: "label", title: `${c.heard} → ${c.written}`, meta: c.learnt ? "Learnt" : "",
        action: "Remove", onclick: () => { c.deleted = true; c.edited = now(); saveVocab(); drawWords(); } })));
  };
  drawWords();
  const word = field("A word", { placeholder: "A name or word to get right", maxlength: 80 });
  const heard = field("Heard as", { placeholder: "Heard as", maxlength: 80 });
  const written = field("Written as", { placeholder: "Written as", maxlength: 80 });
  const add = (title, onclick) => el("c-button", { label: "Add", title, variant: "secondary", size: "small", onclick });
  const addWord = () => {
    if (word.value.trim()) { v.words.push({ text: word.value.trim(), edited: now(), deleted: false }); word.value = ""; saveVocab(); drawWords(); }
  };
  const addFix = () => {
    if (heard.value.trim() && written.value.trim()) {
      v.corrections.push({ heard: heard.value.trim(), written: written.value.trim(), edited: now(), deleted: false });
      heard.value = ""; written.value = ""; saveVocab(); drawWords();
    }
  };
  const apps = el("div", { className: "card rows" },
    ...a.modes.map((m) => el("c-row", { icon: "laptop", title: m.app, meta: m.never ? "Never dictated into" : "",
      end: m.never ? null : select(`Mode for ${m.app}`, MODES, m.mode, (x) => { m.mode = x; saveAccount({ modes: a.modes }); }) })));

  const lines = el("div", { className: "card rows" },
    ...(s.apps ?? []).map((x) => el("c-row", { icon: "laptop", title: x.app,
      end: toggle(`Line breaks in ${x.app}`, x.lines, (on) => { a.line_breaks = { ...a.line_breaks, [x.key]: on }; saveAccount({}); }) })));

  // the choice for all apps, then each app dictated into lately, which follows it until it has one of its own
  const anyTone = el("c-row", { icon: "text", title: "Other apps", meta: TONED[a.tone] ?? TONED.full,
    end: select("Tone in other apps", TONES, a.tone ?? "full", (x) => { anyTone.update({ meta: TONED[x] }); saveAccount({ tone: x }); }) });
  const tones = el("div", { className: "card rows" }, anyTone,
    ...(s.apps ?? []).map((x) => el("c-row", { icon: "laptop", title: x.app,
      end: select(`Tone in ${x.app}`, [["", "As in other apps"], ...TONES], x.tone ?? "", (t) => {
        const { [x.key]: was, ...rest } = a.tones ?? {};
        saveAccount({ tones: t ? { ...rest, [x.key]: t } : rest });
      }) })));

  return [
    section("What is said",
      el("c-row", { icon: "mic", title: "Clean up", meta: "Punctuation, fillers and self-corrections, by a model on this device",
        end: toggle("Clean up", a.clean_up, (on) => saveAccount({ clean_up: on })) }),
      el("c-row", { icon: "mic", title: "Clean up Chinese too", meta: "Off: Chinese is typed as heard, with no wait. The clean-up model is not good at Chinese yet",
        end: toggle("Clean up Chinese too", !!a.clean_up_chinese, (on) => saveAccount({ clean_up_chinese: on })) }),
      el("c-row", { icon: "clock", title: "Keep what you dictate",
        end: select("Keep dictations", KEEP, a.history, (x) => saveAccount({ history: x })) }),
      secretRow),
    block("This device", keyNote, commandNote, el("div", { className: "card rows" },
      keyRow, ownRow, commandRow,
      modelRow,
      el("c-row", { icon: "globe", title: "Language",
        end: select("Language", LANGS, d.languages.length === 1 ? d.languages[0] : "", (x) => saveDevice({ languages: x ? [x] : [] })) }))),
    block("Words and corrections", words, el("div", { className: "card rows" },
      el("c-row", { icon: "plus", title: "Add a word", end: el("span", { className: "dic-fix" }, word, add("Add the word", addWord)) }),
      el("c-row", { icon: "plus", title: "Add a correction", end: el("span", { className: "dic-fix" }, heard, written, add("Add the correction", addFix)) }))),
    a.modes.length ? block("Apps", apps) : null,
    block("Tone", tones),
    s.apps?.length ? block("Line breaks", lines) : null,
  ];
} });

export const screens = { dictationSettings };
