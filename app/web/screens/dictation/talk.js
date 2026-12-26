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

// Listens until `stop` or `cancel`. `heard`: the words so far; `done`: all of them; `failed`: what to say
export async function talk({ heard, done, failed }) {
  const { run } = await ask({ do: "talk" });
  let on = true;
  const timer = setInterval(async () => {
    try {
      const l = await ask({ do: "level" });
      if (!on) return;
      if (l.run !== run) { end(); failed("The recording ended"); } else if (l.heard) heard(l.heard);
    } catch { /* asked again in a moment; at a lock the page goes */ }
  }, 500);
  const end = () => { on = false; clearInterval(timer); };
  return {
    async stop() {
      if (!on) return;
      end();
      try { done((await ask({ do: "talked", run })).text); } catch (e) { failed(e); }
    },
    cancel() {
      if (!on) return;
      end();
      ask({ do: "talked", run, drop: true }).catch(() => { /* locked meanwhile: the recording went with it */ });
    },
  };
}

// The button beside a composer's field; not there where nobody can be heard
export function talkButton(field, { size } = {}) {
  let going = null, put = null;
  const b = el("c-iconbutton", { icon: "mic", label: "Speak", className: "talk", size, hidden: true });
  const paint = () => { b.update({ label: going ? "Stop speaking" : "Speak" }); b.classList.toggle("live", !!going); };
  const over = () => { going = null; paint(); };
  const place = (words) => {
    if (!field.isConnected || !put(words)) { going?.cancel(); over(); }
  };
  b.onclick = async () => {
    b.disabled = true;
    try {
      if (going) await going.stop();
      else {
        put = placer(field);
        going = await talk({ heard: place, done: (t) => { if (t) place(t); over(); }, failed: (e) => { over(); fail(e); } });
        paint();
      }
    } catch (e) { over(); fail(e); }
    b.disabled = false;
    if (field.isConnected) field.focus();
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
