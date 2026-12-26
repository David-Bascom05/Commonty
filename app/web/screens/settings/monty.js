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
      el("c-button", { label: "Delete all", variant: "danger", size: "small", onclick: clear }))) : title, list);
    if (!state) { list.replaceChildren(el("c-empty", { quiet: true, title: "Loading…" })); return; }
    list.replaceChildren(...(state.notes.length ? state.notes.map(noteRow) : [el("c-empty", { quiet: true, title: "Nothing yet", line: "Say “remember that…” and it shows up here." })]));
  }

  function noteRow(n) {
    const row = el("c-row", { icon: "comment", title: n.text, badge: n.new ? "New" : undefined,
      action2: "Edit", rename: { ariaLabel: "What Monty remembers", maxLength: 300 }, action: "Delete", danger: true });
    row.onrename = (text) => call({ do: "memory_edit", id: n.id, text });
    row.onaction = () => call({ do: "memory_delete", id: n.id });
    return row;
  }

  const clear = () => confirmPopup({ title: "Delete everything Monty remembers?", text: "This cannot be undone.", yes: "Delete all", onyes: () => call({ do: "memory_delete_all" }) });

  draw();
  call({ do: "memory_list" });
  return el("c-sections", { className: "tab" },
    el("section", { className: "sect" }, el("h2", { text: "Memory" }), switchRow),
    notes);
}
