// The screen of the example app in layers.md. A real one is
// app/web/screens/<app>/<app>.js; .github/tests/test_web.py runs this one
"use strict";
import { el } from "../../shared/kit/dom.js";
import { invoke, fail } from "../../app.js";

const ask = (action) => invoke("notes", { action });
// what the device refused, for when the screen is opened again
let refused = null;
// the note shown: { field, said, words, stamp, typed, timer, last }
let shown = null;

// One save after the other, each typed on the stamp the last one gave
function save(o) {
  clearTimeout(o.timer);
  o.last = o.last.then(async () => {
    if (!o.typed) return;
    o.typed = false;
    try {
      o.stamp = (await ask({ do: "type", text: o.field.value, stamp: o.stamp })).stamp;
      refused = null;
      o.said.textContent = o.typed ? "Saving…" : "Saved";
    } catch (e) {
      // the text stays in the field, and here if the screen was left
      o.typed = true;
      refused = { text: o.field.value, stamp: o.stamp };
      o.said.textContent = `Not saved: ${e?.message ?? e}`;
    }
  });
  return o.last;
}

async function read(o) {
  const [note, words] = await Promise.all([ask({ do: "open" }), ask({ do: "words" })]);
  if (shown !== o) return;
  o.words.textContent = words === null ? "" : `Words: ${words}`;
  // never over what is being typed
  if (o.typed || document.activeElement === o.field) return;
  o.field.value = refused?.text ?? note.text;
  o.stamp = refused ? refused.stamp : note.stamp;
  o.field.disabled = false;
  if (refused) {
    o.typed = true;
    save(o);
  }
}

const notes = {
  frame: "app",
  service: "Notes",
  render() {
    const o = { stamp: null, typed: false, timer: 0, last: Promise.resolve(), said: el("span", { role: "status" }), words: el("span", {}) };
    o.field = el("textarea", { ariaLabel: "Note", disabled: true, oninput: () => {
      o.typed = true;
      o.said.textContent = "Saving…";
      clearTimeout(o.timer);
      o.timer = setTimeout(() => save(o), 400);
    } });
    shown = o;
    read(o).catch(fail);
    return el("div", {}, o.field, o.said, o.words);
  },
  // the device's `tell_page("notes")`, or a sync that brought files of Notes'.
  // Without it the whole screen is drawn anew, unless a field has the focus
  changed(services) {
    if (shown && services.includes("notes")) read(shown).catch(fail);
  },
  leave() {
    if (shown) save(shown);
    shown = null;
  },
};

export const screens = { notes };
