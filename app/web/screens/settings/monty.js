// Settings, Monty: what he remembers, visible and editable (docs/design/
// monty.md, Memory). Text is the member's own words, drawn as text.
"use strict";

import { el } from "../../kit/dom.js";
import { confirmPopup } from "../../kit/popup.js";
import { go, invoke, fail, toast } from "../../app.js";
import { allOf } from "../../monty/own.js";

// Mania mode (docs/design/monty.md): the switch, who writes, and his wardrobe
function maniaPart() {
  const part = el("section", { className: "sect" }), wardrobe = el("section", { className: "sect monty-wardrobe", hidden: true });
  let w = null, busy = false, said = "";
  const corner = (detail) => new Promise((done) => { document.dispatchEvent(new CustomEvent("monty-own", { detail: { ...detail, done } })); });
  const call = async (action) => {
    try { w = await invoke("ai", { action }); if (action.do !== "wardrobe") corner({}); } catch (e) { if (!w) { part.replaceChildren(el("h2", { text: "Mania mode" }), el("c-empty", { quiet: true, failure: e })); return; } fail(e); }
    draw();
  };
  const play = async (t) => { const why = await corner({ play: t }); if (why && why !== "locked") toast(why, "error"); if (t.worn) call({ do: "wardrobe" }); };
  const write = async () => { busy = true; said = ""; draw(); said = await corner({ write: true }); busy = false; await call({ do: "wardrobe" }); };

  function writer() {
    if (!w.writes) return el("c-row", { icon: "spark", title: "Who writes new ones", meta: "Nobody yet. It takes a provider or ChatGPT under “Monty answers with”; the models on this device and on a box are too small for it.",
      end: el("c-button", { label: "Choose", variant: "secondary", size: "small", onclick: () => document.dispatchEvent(new CustomEvent("monty-models")) }) });
    const paid = !w.who.id.startsWith("provider chatgpt ");
    return el("c-row", { icon: "spark", title: `${w.who.name} writes new ones`, meta: `At most 3 a day, while you are away from the keyboard. It gets Commonty's instructions and his earlier things, and nothing of yours. ${paid ? "Your key pays for it." : "It counts towards your plan."}`,
      end: w.on ? el("c-button", { label: busy ? "Writing…" : "Write one now", busy, disabled: busy || w.full || !w.left, variant: "secondary", size: "small", onclick: write }) : null });
  }
  function draw() {
    const on = el("c-toggle", { label: "Mania mode", checked: w.on });
    on.addEventListener("change", (e) => call({ do: "wardrobeOn", on: e.detail }));
    const rows = [el("c-row", { icon: "smile", title: "Dress up and play scenes", meta: "Small programs he writes himself. They can't touch the app.", end: on }), writer()];
    const all = allOf(w), worn = all.filter((t) => t.worn);
    if (w.on) {
      const sel = el("c-select", { label: "He wears", bare: true, size: "small", value: worn.some((t) => t.id === w.wears) || w.wears === "none" ? w.wears : "",
        options: [{ value: "", label: "What he likes" }, { value: "none", label: "Nothing" }, ...worn.map((t) => ({ value: t.id, label: t.name }))] });
      sel.addEventListener("change", () => call({ do: "wardrobeWear", id: sel.value }));
      rows.push(el("c-row", { icon: "comment", title: "He wears", end: sel }));
    }
    const note = busy ? null : said ? el("c-notice", { tone: "warn", text: said }) : w.on && w.writes && w.full ? el("c-notice", { text: "The wardrobe is full. Throw something away and he goes on writing." }) : w.on && w.writes && !w.left ? el("c-notice", { text: "He has written enough for today." }) : null;
    part.replaceChildren(...[el("h2", { text: "Mania mode" }), el("div", { className: "card rows" }, ...rows), note].filter(Boolean));
    wardrobe.hidden = !w.on;
    if (!w.on) { wardrobe.replaceChildren(); return; }
    // his own words, as text and in quotes
    wardrobe.replaceChildren(el("h2", { text: "Wardrobe" }), el("div", { className: "card rows" }, ...(all.length ? all.map((t) => el("c-row", { icon: t.worn ? "person" : "play", title: t.name, meta: t.reason ? `“${t.reason}”` : undefined,
      end: el("span", { className: "end" }, el("c-button", { label: t.worn ? "Wear" : "Play", says: `${t.worn ? "Wear" : "Play"}: ${t.name}`, variant: "secondary", size: "small", disabled: t.worn && w.wears === t.id, onclick: () => play(t) }),
        el("c-iconbutton", { icon: "trash", label: `Throw away: ${t.name}`, onclick: () => call({ do: "wardrobeDrop", id: t.id }) })) })) : [el("c-empty", { quiet: true, title: "Empty", line: "What he writes shows up here." })])));
  }
  call({ do: "wardrobe" });
  return [part, wardrobe];
}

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
    notes, ...maniaPart());
}
