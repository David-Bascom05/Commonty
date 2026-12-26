// Settings, Monty: what he remembers, visible and editable (docs/design/
// monty.md, Memory). Text is the member's own words, drawn as text.
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { invoke, fail } from "../../app.js";

export function montyTab() {
  const list = el("div", { className: "card rows" });
  const tab = el("c-sections", { className: "tab" });
  const switchRow = el("div", { className: "card rows" });
  let state = { on: true, notes: [] };

  const call = async (action) => {
    try { state = await invoke("monty", { action }); } catch (e) { fail(e); }
    draw();
  };

  function draw() {
    const on = el("c-toggle", { label: "Remember things between conversations", checked: state.on });
    on.addEventListener("change", (e) => call({ do: "memory_switch", on: e.detail }));
    switchRow.replaceChildren(el("c-row", { icon: "person", title: "Remember things between conversations", meta: state.on ? "On: he remembers what you tell him, and you can change it here" : "Off: nothing is read or written; notes you have are kept, unused", end: on }));
    list.replaceChildren(...(state.notes.length ? state.notes.map(noteRow) : [el("c-row", { icon: "info", title: "Nothing yet", meta: "Say \u201cremember that\u2026\u201d and it shows up here." })]));
    clear.hidden = state.notes.length === 0;
  }

  function noteRow(n) {
    // as wide as its row and as high as its words: `under` holds the same words
    const text = el("textarea", { value: n.text, rows: 1, maxLength: 300, ariaLabel: "What Monty remembers" });
    const under = el("div", { className: "monty-note" }, text), words = () => { under.dataset.words = text.value; };
    // one line of words, however it is typed or pasted; Enter is done
    text.addEventListener("input", () => { if (/[\r\n]/.test(text.value)) text.value = text.value.replace(/[\r\n]+/g, " "); words(); });
    text.addEventListener("keydown", (e) => { if (e.key === "Enter" && !e.isComposing) { e.preventDefault(); text.blur(); } });
    text.addEventListener("change", () => call({ do: "memory_edit", id: n.id, text: text.value }));
    words();
    const del = el("c-button", { label: "Delete", variant: "quiet", size: "tiny" });
    del.addEventListener("click", () => call({ do: "memory_delete", id: n.id }));
    return el("div", { className: "monty-note-row" }, under, el("span", { className: "end" }, n.new ? el("c-badge", { text: "New", tone: "green" }) : null, del));
  }

  const clear = el("c-button", { label: "Delete all", variant: "danger", size: "small" });
  clear.addEventListener("click", () => confirmPopup({ title: "Delete everything?", text: "Monty forgets everything he remembers about you.", yes: "Delete all", safe: true,
    onyes: () => call({ do: "memory_delete_all" }) }));

  tab.append(
    el("section", { className: "sect" }, el("h2", { text: "Memory" }), switchRow),
    el("section", { className: "sect" }, el("div", { className: "sect-head" }, el("h2", { text: "What Monty remembers" }), el("div", { className: "buttons" }, clear)), list));
  draw();
  call({ do: "memory_list" });
  return tab;
}
