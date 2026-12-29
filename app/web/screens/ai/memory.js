// What the person asked to have remembered (docs/design/ai.md, Memory): the
// lines in the settings, and beside a question those that go with it
"use strict";

import { el } from "../../kit/dom.js";
import { popup, confirmPopup } from "../../kit/popup.js";
import { fail, go, toast } from "../../app.js";
import { ai, ask, mayGo } from "./state.js";

const MOST_LINE = 300;
const lines = () => ai.state?.memory ?? [];
const took = (r) => { ai.state.memory = r.memory; if (r.settings) ai.state.settings = r.settings; ai.draw?.(); };

// a line to add (`text`: to begin with) or, of `line`, to change
export function writeLine({ text = "", line = null } = {}) {
  const field = el("c-field", { label: "Remember about you", lines: 3, maxlength: MOST_LINE, value: line?.text ?? text.trim().slice(0, MOST_LINE) });
  const save = el("c-button", { label: line ? "Save" : "Remember", size: "small", onclick: async () => {
    save.disabled = true;
    try {
      took(await ask({ do: line ? "memoryEdit" : "memoryAdd", id: line?.id, text: field.value }));
      pop.close();
      if (!line) toast("Remembered");
    } catch (e) { fail(e); save.disabled = false; }
  } });
  const pop = popup({ title: line ? "Change this line" : "Remember", className: "small", body: field,
    foot: [el("c-button", { label: "Cancel", variant: "secondary", size: "small", onclick: () => pop.close() }), save] });
  field.focus();
}

// for the settings: where it may go, and every line, changed or deleted one by one
export function memoryRows() {
  const sel = el("c-select", { className: "ai-monty", label: "Use what is remembered", bare: true, size: "small", value: mayGo("memory"),
    options: [{ value: "off", label: "Off" }, { value: "own", label: "Your devices and boxes" }, { value: "all", label: "Providers and ChatGPT too" }] });
  sel.onchange = () => ask({ do: "memoryTo", to: sel.value }).then(took).catch(fail);
  const all = lines();
  const forget = (l) => ask({ do: "memoryDelete", id: l.id }).then(took).catch(fail);
  const row = (is, on) => { const r = el("c-row", is); return Object.assign(r, on); };
  if (mayGo("memory") === "off" && !all.length) return [row({ icon: "star", title: "Use what is remembered", end: sel })];
  return [
    row({ icon: "star", title: "Use what is remembered", meta: "Only lines you wrote or chose. You see them before they go with a question", end: sel }),
    ...all.map((l) => el("div", { className: "ai-line" }, el("span", { text: l.text ?? "This line can't be read now" }),
      l.text ? el("c-iconbutton", { icon: "pen", label: "Change this line", size: "small", onclick: () => writeLine({ line: l }) }) : null,
      el("c-iconbutton", { icon: "trash", label: "Delete this line", size: "small", onclick: () => forget(l) }))),
    row({ icon: "plus", title: "Add a line", action: "Add", ...(all.length > 1 ? { action2: "Delete all" } : {}) }, {
      onaction: () => writeLine(),
      onaction2: () => confirmPopup({ title: "Delete every line?", text: "They go from all your devices as they sync.", yes: "Delete all", onyes: () => ask({ do: "memoryClear" }).then(took) }),
    }),
  ];
}

// Beside the composer: the lines that go with the next question. Those never
// sent before are shown whole; the others behind a press. `lines()`: those that
// were last drawn, in the words they were drawn in, whatever has come since; or
// null when they are left out of this chat
export function remembered(out, changed) {
  const node = el("div", { className: "ai-remembered", hidden: true });
  let provider = false, open = false, seen = [];
  const goes = () => { const may = mayGo("memory"); return may === "off" || (provider && may !== "all") ? [] : lines().filter((l) => l.text && (provider || l.here)); };
  const draw = () => {
    const all = goes(), fresh = all.filter((l) => !l.shown);
    node.hidden = !all.length;
    seen = all.map(({ id, text }) => ({ id, text }));
    if (!all.length) return;
    const flip = (label, does) => el("c-button", { label, variant: "quiet", size: "tiny", onclick: () => { does(); draw(); changed(); } });
    if (out) { node.replaceChildren(el("span", { text: "What is remembered is left out of this chat" }), flip("Use it", () => { out = false; })); return; }
    const shown = open ? all : fresh;
    node.replaceChildren(
      el("span", { text: fresh.length ? "Goes with your question, as you asked to have it remembered:" : `${all.length} remembered ${all.length === 1 ? "line goes" : "lines go"} with your question` }),
      ...(shown.length < all.length || open ? [flip(open ? "Hide" : "Show all", () => { open = !open; })] : []),
      flip("Leave out", () => { out = true; }),
      el("c-button", { label: "Edit", variant: "quiet", size: "tiny", onclick: () => go("aiSettings") }),
      ...(shown.length ? [el("ul", {}, ...shown.map((l) => el("li", { text: l.text })))] : []));
  };
  return { el: node, lines: () => (out ? null : seen), draw(to = provider) { provider = to; draw(); } };
}
