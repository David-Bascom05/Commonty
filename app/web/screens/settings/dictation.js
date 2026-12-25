// Settings, Dictation (docs/design/dictation.md, The app): what is the
// account's (clean-up, how long dictations are kept, recordings, subtitles
// for Movies, the apps' modes, the vocabulary) and what is this device's
// (the shortcuts, the languages, helping the member's other devices). The
// account's choices are kept in its own storage, the same on every device.
// Back returns to the Dictation app.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, go } from "../../app.js";

const ask = (action) => invoke("dictation", { action });

const section = (title, body) => el("section", { className: "sect" }, el("h2", { text: title }), body);

const select = (label, options, value, change) => el("c-select", { label, bare: true, size: "small", value,
  options: options.map(([v, text]) => ({ value: v, label: text })), onchange: (e) => change(e.detail) });
const field = (label, more) => el("c-field", { label, bare: true, ...more });

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return t;
}

const KEEP = [["off", "Not kept"], ["day", "A day"], ["week", "A week"], ["month", "A month"], ["year", "A year"], ["forever", "Forever"]];
const MODES = [["clean", "Clean up"], ["raw", "As heard"], ["code", "Code (never a new line)"]];
const LANGS = [["", "Detect"], ["en", "English"], ["zh", "Chinese"], ["es", "Spanish"], ["fr", "French"], ["de", "German"], ["ja", "Japanese"], ["ko", "Korean"], ["pt", "Portuguese"], ["ru", "Russian"], ["it", "Italian"],
  // not in Qwen3-ASR: recognised by Whisper, which is fetched when one of them is chosen
  ["he", "Hebrew (Whisper)"], ["uk", "Ukrainian (Whisper)"], ["bn", "Bengali (Whisper)"], ["ur", "Urdu (Whisper)"], ["sw", "Swahili (Whisper)"], ["ta", "Tamil (Whisper)"]];

export function dictationTab() {
  const body = el("div", { className: "tab dictation-tab" }, el("div", { className: "empty", text: "Loading…" }));
  ask({ do: "state" }).then((s) => {
    const a = s.account;
    const d = s.device;
    const v = s.vocabulary;
    const saveAccount = (change) => { Object.assign(a, change); ask({ do: "setAccount", account: a }).catch(fail); };
    const saveDevice = (change) => { Object.assign(d, change); ask({ do: "setDevice", device: d }).catch(fail); };
    const saveVocab = () => ask({ do: "setVocabulary", vocabulary: v }).catch(fail);
    const now = () => Math.floor(Date.now() / 1000);

    // is the shortcut held, and if not why (the page asks again while it is open)
    const keyNote = el("c-notice", { hidden: true });
    const tellKey = async () => {
      try {
        const { hotkey, trigger } = await ask({ do: "status" });
        // a shortcut the desktop gave (Wayland: the person may have changed it in the desktop's own dialog) is shown as it is
        const text = hotkey && hotkey !== "on" ? hotkey : trigger ? `Your desktop set the shortcut as ${trigger}.` : "";
        keyNote.hidden = !text;
        // a shortcut the desktop gave is news, not a problem
        if (keyNote.text !== text) keyNote.update({ tone: hotkey && hotkey !== "on" ? "warn" : "ok", text });
      } catch { /* not shown now */ }
    };
    tellKey();
    const keyTimer = setInterval(() => { if (!body.isConnected) clearInterval(keyTimer); else tellKey(); }, 3000);
    const words = el("div", { className: "card rows" });
    const drawWords = () => {
      words.replaceChildren(
        ...v.words.filter((w) => !w.deleted).map((w) => el("c-row", { icon: "label", title: w.text,
          action: "Remove", onclick: () => { w.deleted = true; w.edited = now(); saveVocab(); drawWords(); } })),
        ...v.corrections.filter((c) => !c.deleted).map((c) => el("c-row", { icon: "label", title: `${c.heard} → ${c.written}`,
          action: "Remove", onclick: () => { c.deleted = true; c.edited = now(); saveVocab(); drawWords(); } })));
    };
    drawWords();
    const word = field("A word", { placeholder: "A name or word to get right", maxlength: 80 });
    const heard = field("Heard as", { placeholder: "Heard as", maxlength: 80 });
    const written = field("Written as", { placeholder: "Written as", maxlength: 80 });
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

    body.replaceChildren(
      el("div", {}, el("c-button", { label: "Dictation", icon: "back", size: "small", variant: "quiet", onclick: () => go("dictation") })),
      section("What is said", el("div", { className: "card rows" },
        el("c-row", { icon: "mic", title: "Clean up", meta: "Punctuation, fillers and self-corrections, by a model on this device",
          end: toggle("Clean up", a.clean_up, (on) => saveAccount({ clean_up: on })) }),
        el("c-row", { icon: "mic", title: "Clean up Chinese too", meta: "Off: Chinese is typed as heard, with no wait. The clean-up model is not good at Chinese yet",
          end: toggle("Clean up Chinese too", !!a.clean_up_chinese, (on) => saveAccount({ clean_up_chinese: on })) }),
        el("c-row", { icon: "clock", title: "Keep what you dictate",
          end: select("Keep dictations", KEEP, a.history, (x) => saveAccount({ history: x })) }),
        el("c-row", { icon: "film", title: "Subtitles for Movies", meta: "Made on your devices, only for videos without any",
          end: toggle("Subtitles for Movies", a.subtitles_for_movies, (on) => saveAccount({ subtitles_for_movies: on })) }))),
      section("This device", el("div", {}, keyNote, el("div", { className: "card rows" },
        el("c-row", { icon: "key", title: "Shortcut", meta: "Hold to talk, or tap to start and stop",
          end: field("Shortcut", { value: d.hotkey, maxlength: 60, onchange: (e) => saveDevice({ hotkey: e.target.value.trim() }) }) }),
        el("c-row", { icon: "key", title: "Command shortcut", meta: "Say what to do with the selected text",
          end: field("Command shortcut", { value: d.command_hotkey, maxlength: 60, onchange: (e) => saveDevice({ command_hotkey: e.target.value.trim() }) }) }),
        el("c-row", { icon: "globe", title: "Language",
          end: select("Language", LANGS, d.languages.length === 1 ? d.languages[0] : "", (x) => saveDevice({ languages: x ? [x] : [] })) }),
        el("c-row", { icon: "laptop", title: "Help my other devices", meta: "Lets a phone use this computer's models",
          end: toggle("Help my other devices", d.helper, (on) => saveDevice({ helper: on })) })))),
      section("Words and corrections", el("div", {}, words,
        el("div", { className: "card rows" },
          el("c-row", { icon: "plus", title: "Add a word", end: word, action: "Add", onclick: addWord }),
          el("c-row", { icon: "plus", title: "Add a correction", end: el("span", { className: "dic-fix" }, heard, written), action: "Add", onclick: addFix })))),
      section("Apps", apps));
  }).catch((e) => { body.replaceChildren(el("div", { className: "empty", text: "Dictation settings could not be read." })); fail(e); });
  return body;
}
