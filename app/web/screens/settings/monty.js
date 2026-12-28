// Settings, Monty: what he remembers, visible and editable (docs/design/
// monty.md, Memory). Text is the member's own words, drawn as text.
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { invoke, fail } from "../../app.js";

export function montyTab() {
  const list = el("div", { className: "card rows" });
  const switchRow = el("div", { className: "card rows" });
  const notes = el("section", { className: "sect" });
  // what he remembers, once it was read: nothing is said of it before
  let state = null;

  const call = async (action) => {
    try { state = await invoke("monty", { action }); }
    catch (e) {
      if (!state) { list.replaceChildren(el("c-empty", { quiet: true, failure: e })); return; }
      fail(e);
    }
    draw();
  };

  function draw() {
    const on = el("c-toggle", { label: "Remember things between conversations", checked: Boolean(state?.on), disabled: !state });
    on.addEventListener("change", (e) => call({ do: "memory_switch", on: e.detail }));
    switchRow.replaceChildren(el("c-row", { icon: "comment", title: "Remember things between conversations", meta: state && !state.on ? "Your notes are kept, unused" : undefined, end: on }));
    const title = el("h2", { text: "What Monty remembers" });
    notes.replaceChildren(state?.notes.length ? el("div", { className: "sect-head" }, title, el("div", { className: "buttons" },
      el("c-button", { label: "Delete all", variant: "secondary", size: "small", onclick: clear }))) : title, list);
    if (!state) { list.replaceChildren(el("c-empty", { quiet: true, title: "Loading…" })); return; }
    list.replaceChildren(...(state.notes.length ? state.notes.map(noteRow) : [el("c-empty", { quiet: true, title: "Nothing yet", line: "Say “remember that…” and it shows up here." })]));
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
    const del = el("c-button", { label: "Delete", variant: "secondary", size: "small" });
    del.addEventListener("click", () => call({ do: "memory_delete", id: n.id }));
    return el("div", { className: "monty-note-row" }, under, el("span", { className: "end" }, n.new ? el("c-badge", { text: "New", tone: "green" }) : null, del));
  }

  const clear = () => confirmPopup({ title: "Delete everything?", text: "Monty forgets everything he remembers about you.", yes: "Delete all", safe: true,
    onyes: () => call({ do: "memory_delete_all" }) });

  draw();
  call({ do: "memory_list" });
  return el("c-sections", { className: "tab" },
    el("section", { className: "sect" }, el("h2", { text: "Memory" }), switchRow),
    notes);
}
