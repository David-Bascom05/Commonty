// Selected text (docs/design/dictation.md, Commands on selected text): a text, a part of it selected, and what is said to be done with
// it. The answer is read before it is written over the selected words, and Undo brings those back.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail } from "../../app.js";
import { canTalk, talk } from "./talk.js";
import { over, selected } from "./over.js";

const ask = (action) => invoke("rewrite", { action });
const COMMANDS = [["shorter", "Shorter"], ["grammar", "Fix the grammar"], ["list", "As a list"], ["email", "As an email"]];

export function rewritePage() {
  // `was`: the words asked about; `going`: the microphone; `turn`: whose answer is waited for; `by`: who is named here, and alone is asked
  let was = null, going = null, turn = 0, back = null, by = null;
  const text = el("textarea", { className: "dic-edit dic-try", ariaLabel: "Text", placeholder: "Write or paste a text here and select a part of it", spellcheck: true }); // a page to write on, its spelling checked: c-field's is not
  const small = (label, onclick, variant = "secondary") => el("c-button", { label, size: "small", variant, onclick });
  const buttons = COMMANDS.map(([say, label]) => small(label, () => change(say)));
  const mic = el("c-iconbutton", { icon: "mic", label: "Say what to do", size: "small", className: "talk", hidden: true, onclick: () => speak() });
  const stop = small("Stop", () => { turn++; waits(false); tell(""); ask({ do: "stop" }).catch(fail); });
  const said = el("p", { className: "dic-hint", role: "status" });
  const answer = el("p", { className: "dic-say" });
  const replace = small("Replace", () => {
    back = over(text, was, answer.textContent);
    if (!back) return tell("Other words are selected now, so nothing was replaced");
    show("");
    undo.hidden = false;
    text.focus();
  }, "primary");
  const card = el("div", { className: "dic-row dic-answer", hidden: true }, el("div", { className: "dic-text" }, answer), replace, small("Discard", () => show("")));
  const undo = small("Undo", () => {
    if (!back()) tell("The text was changed since, so it stays");
    undo.hidden = true;
    text.focus();
  });
  undo.hidden = stop.hidden = true;

  const tell = (words) => { said.textContent = words; };
  const show = (words) => { answer.textContent = words; card.hidden = !words; };
  const who = el("span", { className: "dic-meta" }), again = el("span");
  // Says who is asked, before anything is sent; the name, or "": the choice cannot be read
  const named = (w) => {
    const name = w.name || (w.id === "own" ? "your box" : "");
    by = name ? w.id : null;
    who.textContent = !name ? "Choose who answers as Monty in the settings of AI" : `Answered by ${name}${w.away ? ", which gets the selected text" : ""}`;
    return name && name[0].toUpperCase() + name.slice(1);
  };
  const paint = () => { const none = !by || !selected(text).text.trim() || !stop.hidden; for (const b of [...buttons, mic]) b.update({ disabled: none && !(b === mic && going) }); };
  const waits = (on) => { stop.hidden = !on; paint(); };

  async function change(say) {
    const mine = ++turn;
    was = selected(text);
    show("");
    undo.hidden = true;
    again.replaceChildren();
    tell("Writing…");
    waits(true);
    try {
      const r = await ask({ do: "change", text: was.text, say, by });
      if (mine !== turn) return;
      // somebody else answers since this page named one: nothing was sent
      if (r.who) {
        const name = named(r.who);
        tell(name ? `${name} answers now, so nothing was sent` : "");
        if (name) again.replaceChildren(small(`Ask ${name}`, () => change(say)));
        return waits(false);
      }
      tell(r.why ?? "");
      show(r.text ?? "");
    } catch (e) { if (mine === turn) { tell(""); fail(e); } }
    if (mine === turn) waits(false);
  }

  const quiet = () => { going = null; mic.update({ label: "Say what to do" }); mic.classList.remove("live"); paint(); };
  async function speak() {
    if (going) { const g = going; tell("Writing…"); await g.stop(); return; }
    try {
      going = await talk({ here: () => mic.isConnected && !document.hidden, gone: quiet, heard: tell, failed: (e) => { quiet(); tell(""); fail(e); },
        done: (words) => { quiet(); if (words) change(words); else tell("Nothing was heard"); } });
      tell("");
      mic.update({ label: "Stop speaking" });
      mic.classList.add("live");
    } catch (e) { quiet(); fail(e); }
  }

  for (const e of ["select", "keyup", "pointerup", "input"]) text.addEventListener(e, paint);
  // let go outside the field: what is selected is there a moment later
  document.addEventListener("selectionchange", function look() { if (text.isConnected) paint(); else document.removeEventListener("selectionchange", look); });
  paint();
  canTalk().then((yes) => { mic.hidden = !yes; });
  ask({ do: "who" }).then(({ who: w }) => { named(w); paint(); }).catch(fail);
  return el("div", { className: "dic-column" }, el("h1", { className: "dic-title", text: "Selected text" }), text,
    el("div", { className: "dic-tools" }, ...buttons, mic, stop, again, undo, el("span", { className: "grow" }), who), said, card);
}
