// Speaking into a field of another app (docs/design/dictation.md, Speaking
// into a message): AI's composer and Monty's. The words come into the field
// where the cursor is, while they are said; they are never sent by
// themselves, and go into no history.
"use strict";

import { el } from "../../kit/dom.js";
import { watchSizes } from "../../kit/sizes.js";
import { invoke, fail, go, status } from "../../app.js";
import { mineOn } from "../../apps.js";
import { hush } from "../../shared/aloud/aloud.js";
import { placer } from "./place.js";
import { allowed, refuse } from "./dictation.js";

const ask = (action) => invoke("dictation", { action });

// Whether this computer can hear: "yes"; "model" or "off", when a speech model or Dictation itself is still to be had; "no"
export async function hears() {
  if (!status?.unlocked || !status.apps?.includes("dictation")) return "no";
  if (!mineOn("dictation")) return "off";
  try {
    const { models } = await ask({ do: "models" });
    return !models.length ? "no" : models.every((m) => m.ready || !m.required) ? "yes" : "model";
  } catch { return "no"; }
}

export const canTalk = async () => (await hears()) === "yes";

// Listens until `stop` or `cancel`, or until `here` says that its field is gone. `heard`: the words so far; `done`: all
// of them; `failed`: what to say. After `cancel` none of them is called. `gone`: ended, as `here` said so
export async function talk({ heard, done, failed, gone = () => {}, here = () => true }) {
  hush(); // or the microphone hears it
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
    if (!here()) { cancel(); gone(); return; }
    try {
      const l = await ask({ do: "level", run });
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

// Whether it can be seen: in the page, not in a closed panel, not outside the window, and the window not put away
function seen(e) {
  if (!e.isConnected || document.hidden || e.checkVisibility?.({ visibilityProperty: true }) === false) return false;
  const r = e.getBoundingClientRect();
  return r.width > 0 && r.height > 0 && r.right > 0 && r.bottom > 0 && r.left < innerWidth && r.top < innerHeight;
}

// The button beside a composer's field; not there where nobody can be heard. `leads`: where Dictation only wants setting up it
// is there and goes to it, saying so first
export function talkButton(field, { size, leads = false } = {}) {
  let going = null, words = null, can = "no";
  const b = el("c-iconbutton", { icon: "mic", label: "Speak", className: "talk", size, hidden: true });
  // a property, not `update`: at the start of the app the button is made before its part is here (kit/late.js)
  const paint = () => { b.label = going ? "Stop speaking" : can === "yes" ? "Speak" : "Set up speaking"; b.classList.toggle("live", !!going); };
  const over = () => { going = null; words?.end(); watch.disconnect(); paint(); };
  // the microphone is open only while the button that says so can be seen, wherever it stands
  const here = () => seen(field) && seen(b);
  const drop = () => { going?.cancel(); over(); };
  // told at once when a panel closes over it or the page goes; `talk` asks too
  const watch = watchSizes(() => { if (going && !here()) drop(); });
  const place = (text) => { if (!here() || !words.put(text)) drop(); };
  b.onclick = async () => {
    if (can !== "yes") { if (can === "off") go("settings", { tab: "apps" }); else go("dictation"); return; }
    b.disabled = true;
    const tell = going ? fail : refuse;
    try {
      // from here on the microphone is closed: what was said is still put there if the panel goes meanwhile
      if (going) { watch.disconnect(); await going.stop(); } else {
        words = placer(field);
        going = await talk({ here, gone: over, heard: place, done: (t) => { if (t) words.put(t); over(); }, failed: (e) => { over(); if (here()) fail(e); } });
        allowed();
        watch.observe(field);
        paint();
      }
    } catch (e) { over(); tell(e); }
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
  const look = () => hears().then((is) => { if (going) return; can = is; b.hidden = is === "no" || (is !== "yes" && !leads); paint(); });
  field.addEventListener("focus", look);
  look();
  return b;
}
