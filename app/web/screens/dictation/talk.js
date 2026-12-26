// Speaking into a field of another app (docs/design/dictation.md, Speaking
// into a message): AI's composer and Monty's. The words come into the field
// where the cursor is, while they are said; they are never sent by
// themselves, and go into no history.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, status } from "../../app.js";
import { mineOn } from "../../apps.js";
import { placer } from "./place.js";

const ask = (action) => invoke("dictation", { action });

// Dictation is on here, and this computer can hear: its speech model is on it
export async function canTalk() {
  if (!status?.unlocked || !status.apps?.includes("dictation") || !mineOn("dictation")) return false;
  try {
    const { models } = await ask({ do: "models" });
    return models.length > 0 && models.every((m) => m.ready || !m.required);
  } catch { return false; }
}

// Listens until `stop` or `cancel`, or until `here` says that its field is gone. `heard`: the words so far; `done`: all
// of them; `failed`: what to say. After `cancel` none of them is called
export async function talk({ heard, done, failed, here = () => true }) {
  const { run } = await ask({ do: "talk" });
  let on = true, dropped = false;
  const end = () => { on = false; clearInterval(timer); };
  const cancel = () => {
    dropped = true;
    if (!on) return;
    end();
    ask({ do: "talked", run, drop: true }).catch(() => { /* locked meanwhile: the recording went with it */ });
  };
  const timer = setInterval(async () => {
    if (!here()) return cancel();
    try {
      const l = await ask({ do: "level" });
      if (!on) return;
      if (l.run !== run) { end(); failed("The recording ended"); } else if (l.heard) heard(l.heard);
    } catch (e) { if (on) { end(); failed(e); } }
  }, 500);
  return {
    cancel,
    async stop() {
      if (!on) return;
      end();
      try {
        const { text } = await ask({ do: "talked", run });
        if (!dropped) done(text);
      } catch (e) { if (!dropped) failed(e); }
    },
  };
}

// The button beside a composer's field; not there where nobody can be heard
export function talkButton(field, { size } = {}) {
  let going = null, put = null;
  const b = el("c-iconbutton", { icon: "mic", label: "Speak", className: "talk", size, hidden: true });
  const paint = () => { b.update({ label: going ? "Stop speaking" : "Speak" }); b.classList.toggle("live", !!going); };
  const over = () => { going = null; paint(); };
  const here = () => field.isConnected;
  const place = (words) => {
    if (!here() || !put(words)) { going?.cancel(); over(); }
  };
  b.onclick = async () => {
    b.disabled = true;
    try {
      if (going) await going.stop();
      else {
        put = placer(field);
        going = await talk({ here, heard: place, done: (t) => { if (t) place(t); over(); }, failed: (e) => { over(); if (here()) fail(e); } });
        paint();
      }
    } catch (e) { over(); fail(e); }
    b.disabled = false;
    if (here()) field.focus();
  };
  // Enter ends the speaking; the next one sends
  field.addEventListener("keydown", (e) => {
    if (e.key !== "Enter" || !going || e.isComposing) return;
    e.preventDefault();
    e.stopImmediatePropagation();
    b.click();
  }, { capture: true });
  // looked at again when the field is: the model may have come since
  const look = () => canTalk().then((yes) => { if (!going) b.hidden = !yes; });
  field.addEventListener("focus", look);
  look();
  return b;
}
