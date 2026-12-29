// What a person has begun to write in Projects and not sent: a new issue, a
// comment, an answer, an update. Kept in their own file (core's notify.rs) a
// moment after the last key, and at once when the app is locked, closed or put
// away, so it is there again after a restart and on their other devices
"use strict";

import { fail, invoke } from "../../app.js";

const PAUSE = 1000;
let held = new Map(); // what it is for -> the words
let stored = new Map(); // what it is for -> when what is stored of it was kept
let unsaved = new Map(); // what it is for -> which change of it is not stored yet
const sending = new Set(); // what is on its way to be sent
let pause = null, change = 0, saving = Promise.resolve();

export const draftOf = (of) => held.get(of);

export function draft(of, words) {
  if (words) held.set(of, words); else held.delete(of);
  // none was ever stored, so none is taken away
  if (!words && !stored.has(of)) { unsaved.delete(of); return; }
  unsaved.set(of, ++change);
  clearTimeout(pause);
  pause = setTimeout(keepDrafts, PAUSE);
}

// Sent: gone from the page now, and from the file once that is done; `back`:
// it was refused, and is there again
export function sendDraft(of, words = held.get(of)) {
  held.delete(of);
  unsaved.delete(of);
  sending.add(of);
  const mine = held;
  const done = (left) => { if (mine !== held) return; sending.delete(of); if (!held.has(of)) draft(of, left); };
  return { sent: () => done(null), back: () => done(words) };
}

// All of it stored: done when it is. One after the other, so the last words of
// a text are the ones that stay
export function keepDrafts() {
  clearTimeout(pause);
  const mine = stored;
  for (const of of unsaved.keys()) saving = saving.then(async () => {
    const n = mine === stored ? unsaved.get(of) : undefined;
    if (n === undefined) return;
    if (!mine.has(of)) mine.set(of, 0);
    try {
      const { at } = await invoke("projects", { action: { do: "draft", of, words: held.get(of) ?? null } });
      mine.set(of, at);
      if (mine === stored && unsaved.get(of) === n) unsaved.delete(of);
    } catch (e) { fail(e); } // still here, and stored with the next change
  });
  return saving;
}

// As the file has them, from another device too; never under the hands of
// somebody who writes, nor over words of this window not stored yet.
// `there(of)` is told of each
export function takeDrafts(all, there) {
  if (document.activeElement?.closest?.(".etext, .pj-create")) return;
  for (const [of, [at, words]] of Object.entries(all ?? {})) {
    if (at <= (stored.get(of) ?? 0) || unsaved.has(of) || sending.has(of)) continue;
    stored.set(of, at);
    if (words) { held.set(of, words); there(of); } else held.delete(of);
  }
}

export function forgetDrafts() {
  clearTimeout(pause);
  held = new Map(); stored = new Map(); unsaved = new Map(); sending.clear(); pause = null; change = 0; saving = Promise.resolve();
}

window.addEventListener("commonty-finish", (e) => e.detail.push(keepDrafts()));
document.addEventListener("visibilitychange", () => { if (document.hidden) keepDrafts(); });
