// The question whether a word put right is to be written so from now on: beside a dictation in the history (dictation.js), and of the words
// selected in another app (rewrite.js)
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";

const ask = (action) => invoke("dictation", { action });

// Always write this for that? Asked once a dictation was put right (core/voice/src/learn.rs says what is worth it); only a yes teaches
export function learning(id, p, gone) {
  const line = el("div", { className: "dic-tools dic-learn" });
  const said = (text, ...buttons) => line.replaceChildren(el("span", { className: "dic-meta", role: "status", text }), ...buttons);
  const button = (label, variant, action, then) => {
    const b = el("c-button", { label, size: "small", variant, onclick: async () => {
      b.disabled = true;
      try { await ask(action); then(); } catch (e) { fail(e); b.disabled = false; }
    } });
    return b;
  };
  const done = () => { line.remove(); gone?.(); };
  const pair = { heard: p.heard, written: p.written };
  said(`Always write “${p.written}” for “${p.heard}”?${p.everyday ? " It will change every time you say it" : ""}`,
    button("Always", "secondary", { do: "learn", id, ...pair }, () => said(`“${p.written}” is learnt`,
      button("Undo", "quiet", { do: "unlearn", heard: p.heard }, done), el("c-button", { label: "Done", size: "small", variant: "quiet", onclick: done }))),
    button("No", "quiet", { do: "dontLearn", ...pair }, done));
  return line;
}
