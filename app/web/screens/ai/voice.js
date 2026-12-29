// The voice of the computer's own speech service (Linux: app/ai/src/aloud.rs),
// for a window that has none: it is looked for once, when there is an answer to read
"use strict";

import { ask } from "./state.js";
import { speakWith, voices } from "../../shared/aloud/aloud.js";

let asked = false, run = 0, at = null;

export async function systemVoice() {
  if (asked || voices().length) return;
  asked = true;
  try {
    const all = (await ask({ do: "voices" })).voices.map((v) => ({ ...v, localService: true }));
    if (all.length) speakWith({ getVoices: () => all, speak, cancel });
  } catch { asked = false; /* locked meanwhile: looked for again with the next answer */ }
}

// each reading has a number, later than any before it: what comes late for one that is over is not said
function speak(say) {
  if (!at) run = Math.max(run + 1, Date.now());
  at = say;
  ask({ do: "say", run, module: say.voice.module, voice: say.voice.name, text: say.text }).catch(() => { if (at === say) over(true); });
}

function over(failed) {
  const say = at;
  if (failed) { at = null; say?.onerror(); return; }
  say?.onend();
  if (at === say) at = null; // that was the last piece
}

function cancel() {
  if (!at) return;
  at = null;
  ask({ do: "hush", run }).catch(() => { /* locked: the app stopped it itself */ });
}

window.addEventListener("commonty-ai", ({ detail: d }) => { if (d.aloud === run && at) over(Boolean(d.error)); });
