// Selected text (docs/design/dictation.md, Commands on selected text): a text, a part of it selected, and what is said to be done with
// it. The answer is read before it is written over the selected words, and Undo brings those back. The text may be one taken from another
// app by the command shortcut (app/dictation/src/command.rs): then it is that app's words that are written over.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, fail, toast } from "../../app.js";
import { learning } from "./learn.js";
import { canTalk, talk } from "./talk.js";
import { over, selected } from "./over.js";

const ask = (action) => invoke("rewrite", { action });
const there = (action) => invoke("dictation", { action });
const COMMANDS = [["shorter", "Shorter"], ["grammar", "Fix the grammar"], ["list", "As a list"], ["email", "As an email"]];

export function rewritePage() {
  // `was`: the words asked about; `going`: the microphone; `turn`: whose answer is waited for; `by`: who is named here, and alone is asked;
  // `from`: what was taken from another app
  let was = null, going = null, turn = 0, back = null, by = null, asked = "", from = null;
  const text = el("textarea", { className: "dic-edit dic-try", ariaLabel: "Text", placeholder: "Write or paste a text here and select a part of it", spellcheck: true }); // a page to write on, its spelling checked: c-field's is not
  const small = (label, onclick, variant = "secondary") => el("c-button", { label, size: "small", variant, onclick });
  const buttons = COMMANDS.map(([say, label]) => small(label, () => change(say)));
  // nobody is asked for this: the words are compared with the last dictations, on this device
  const teach = small("Learn this", () => learn());
  const taught = el("div");
  const mic = el("c-iconbutton", { icon: "mic", label: "Say what to do", size: "small", className: "talk", hidden: true, onclick: () => speak() });
  const stop = small("Stop", () => { turn++; waits(false); tell(""); ask({ do: "stop" }).catch(fail); });
  const said = el("p", { className: "dic-hint", role: "status" });
  const answer = el("p", { className: "dic-say" });
  const replace = small("Replace", async () => {
    const words = answer.textContent;
    if (from) return inThere(replace, { do: "writeTaken", text: answer.textContent }, (r) => {
      show("");
      undo.hidden = false;
      from.written = true;
      paint();
      tell(r.told ?? "");
      if (r.stays) copies("Copy the answer", words);
    }, () => copies("Copy the answer", words));
    back = over(text, was, answer.textContent);
    if (!back) return tell("Other words are selected now, so nothing was replaced");
    show("");
    undo.hidden = false;
    text.focus();
  }, "primary");
  const card = el("div", { className: "dic-row dic-answer", hidden: true }, el("div", { className: "dic-text" }, answer), replace, small("Discard", () => show("")));
  const undo = small("Undo", () => {
    if (from?.key) return arm("back", `To bring the old words back, go to the text and press ${from.key.replace("_", " ")}`);
    if (from) return inThere(undo, { do: "writeBack" }, () => { undo.hidden = true; from.written = false; paint(); tell(""); }, () => copies("Copy the old text", from.text));
    if (!back()) tell("The text was changed since, so it stays");
    undo.hidden = true;
    text.focus();
  });
  undo.hidden = stop.hidden = true;
  const words = el("p", { className: "dic-say" }), app = el("span", { className: "dic-meta" });
  const given = el("div", { className: "dic-row", hidden: true }, el("div", { className: "dic-text" }, app, words),
    small("Close", () => { there({ do: "leaveTaken", id: from.id }).catch(fail); turn++; waits(false); from = null; show(""); tell(""); again.replaceChildren(); taught.replaceChildren(); undo.hidden = given.hidden = true; text.hidden = false; paint(); }));
  // does it in the other app; what goes wrong is said here, and this window comes back for it
  async function inThere(button, action, done, not) {
    button.update({ disabled: true });
    again.replaceChildren();
    try { done(await there({ ...action, id: from.id })); } catch (e) { tell(String(e?.message ?? e)); not(); }
    button.update({ disabled: false });
  }
  // the way out where it cannot be written there
  const copies = (label, words) => again.replaceChildren(small(label, () => navigator.clipboard.writeText(words).then(() => toast("Copied")).catch(fail)));
  const chosen = () => (from ? { text: from.text } : selected(text));

  const tell = (words) => { said.textContent = words; };
  const show = (words) => {
    answer.textContent = words;
    card.hidden = !words;
    // a desktop that gives no window back: the person goes to the text and presses the key there
    replace.hidden = !!from?.key;
    if (from?.key && !from.written && (words || armed)) arm(words ? { text: words } : null, words && `To replace the selected words, go back to them and press ${from.key.replace("_", " ")}`);
  };
  let armed = null; // one object for each time
  // `then`: what that key does next; this page looks until it is done
  async function arm(then, say) {
    const { id } = from;
    const back = then === "back", way = () => copies(back ? "Copy the old text" : "Copy the answer", back ? from.text : then.text);
    const mine = armed = then ? {} : null;
    if (then) again.replaceChildren();
    try { await there({ do: "armTaken", id, then }); } catch (e) {
      if (armed === mine) armed = null;
      tell(String(e?.message ?? e));
      return then && way();
    }
    if (!then) return;
    tell(say);
    while (armed === mine && from?.id === id && text.isConnected) {
      await new Promise((r) => setTimeout(r, 500));
      const t = await there({ do: "taken" }).catch(() => null); // asked again in half a second; after a lock this page is gone
      if (armed !== mine || from?.id !== id || !t || t.id !== id || t.armed) continue;
      armed = null;
      from.written = t.written;
      undo.hidden = !t.written;
      if (t.written !== back) show("");
      tell(t.told ?? "");
      if (t.copy) way();
      paint();
    }
  }
  const who = el("span", { className: "dic-meta" }), again = el("span");
  // Says who is asked, before anything is sent; the name, or "": the choice cannot be read
  const named = (w) => {
    const name = w.name || (w.id === "own" ? "your box" : "");
    by = name ? w.id : null;
    asked = name;
    who.textContent = !name ? "Choose who answers as Monty in the settings of AI" : `Answered by ${name}${w.away ? ", which gets the selected text" : ""}`;
    return name && name[0].toUpperCase() + name.slice(1);
  };
  const paint = () => { const none = !by || from?.written || !chosen().text.trim() || !stop.hidden; for (const b of [...buttons, mic]) b.update({ disabled: none && !(b === mic && going) }); teach.update({ disabled: !chosen().text.trim() || !stop.hidden }); };
  const waits = (on) => { stop.hidden = !on; paint(); };

  // what was said: false, it is something else that is to be done
  async function learn(say) {
    const mine = ++turn, words = chosen().text;
    let r;
    try { r = await there({ do: "learnFrom", text: words, ...(say ? { say } : {}) }); } catch (e) { tell(String(e?.message ?? e)); return true; }
    if (r.other) return false;
    if (mine !== turn) return true;
    tell(r.why ?? "");
    taught.replaceChildren(...(r.ask ?? []).map((p) => learning(r.id, p)));
    return true;
  }

  async function change(say) {
    const mine = ++turn;
    was = chosen();
    taught.replaceChildren();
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
        if (name) again.replaceChildren(small(`Ask ${asked}`, () => change(say)));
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
        done: (words) => { quiet(); if (words) learn(words).then((did) => did || change(words)); else tell("Nothing was heard"); } });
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
  // named before anything is sent. A text from an app that is known goes with its command at once; any other is read here first
  Promise.all([ask({ do: "who" }), there({ do: "taken" })]).then(async ([{ who: w }, t]) => {
    const name = named(w);
    if (t?.why) tell(t.why);
    else if (t) {
      from = t;
      app.textContent = t.app ? `From ${t.app}` : "From another app";
      words.textContent = t.text;
      given.hidden = false;
      text.hidden = true;
      undo.hidden = !t.written;
      paint();
      if (!t.say) tell("Nothing was heard");
      else if (!t.written && await learn(t.say)) return;
      else if (!t.written && name && t.send) change(t.say);
      else if (!t.written && name) again.replaceChildren(small(`Ask ${asked}`, () => change(t.say)));
    }
    paint();
  }).catch(fail);
  return el("div", { className: "dic-column" }, el("h1", { className: "dic-title", text: "Selected text" }), text, given,
    el("div", { className: "dic-tools" }, ...buttons, teach, mic, stop, again, undo, el("span", { className: "grow" }), who), said, taught, card);
}
