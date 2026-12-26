// What people write in Projects (an issue's description, a comment): kept as
// the plain text they typed and drawn as Markdown, its checklists ticked
// where they are read. A press on the text, or its pen, opens the text itself
"use strict";

import { el } from "../../kit/dom.js";
import { markdown } from "../../kit/markdown.js";

// ---- the text, as typed ----

const TASK = /^(?:[ \t]|> ?|(?:[-*+]|\d{1,9}[.)])[ \t]+)*(?:[-*+]|\d{1,9}[.)])[ \t]+\[(?=[ xX]\][ \t])/;

// where each checklist mark stands in `text`, in order; none inside code
export function tasks(text) {
  const out = [];
  let at = 0, fence = "";
  for (const line of text.split("\n")) {
    const f = /^\s*(`{3,}|~{3,})/.exec(line)?.[1];
    if (fence) { if (f?.startsWith(fence) && !line.trim().slice(f.length)) fence = ""; } else if (f) fence = f;
    else { const m = TASK.exec(line); if (m) out.push(at + m[0].length); }
    at += line.length + 1;
  }
  return out;
}

// `text` with its checklist's mark `n` the other way round
export function ticked(text, n) {
  const at = tasks(text)[n];
  return at === undefined ? text : text.slice(0, at) + (text[at] === " " ? "x" : " ") + text.slice(at + 1);
}

// Enter in a list: what to put in place of `from`..`to`, the next item's mark
// or, on an item with nothing in it, the end of the list. null: a plain Enter
export function nextItem(text, at) {
  const from = text.lastIndexOf("\n", at - 1) + 1;
  const m = /^([ \t]*)(?:([-*+])|(\d{1,8})([.)]))([ \t]+)(\[[ xX]\][ \t]+)?/.exec(text.slice(from, at));
  if (!m) return null;
  const rest = text.slice(from + m[0].length).split("\n", 1)[0];
  if (!rest.trim()) return { from, to: from + m[0].length, text: "" };
  return { from: at, to: at, text: `\n${m[1]}${m[2] ?? Number(m[3]) + 1 + m[4]}${m[5]}${m[6] ? "[ ] " : ""}` };
}

// `mark` put round what is picked, or taken off it; then `a`..`b` is picked
export function marked(text, a, b, mark) {
  const n = mark.length, words = text.slice(a, b);
  const round = text.slice(a - n, a) === mark && text.slice(b, b + n) === mark
    && (n > 1 || text[a - 2] !== mark || text[b + 1] !== mark); // *it* in **it** is not italic yet
  return round && a >= n ? { from: a - n, to: b + n, text: words, a: a - n, b: b - n } : { from: a, to: b, text: mark + words + mark, a: a + n, b: b + n };
}

// ---- the field ----

function put(box, x) {
  box.setSelectionRange(x.from, x.to);
  // as typed: the field's own undo has it
  if (!document.execCommand(x.text ? "insertText" : "delete", false, x.text)) {
    box.setRangeText(x.text, x.from, x.to, "end");
    box.dispatchEvent(new Event("input", { bubbles: true }));
  }
  if (x.a !== undefined) box.setSelectionRange(x.a, x.b);
}

// Every long text of Projects is written in this: a new issue's and an issue's
// description, a comment, one changed, an update, a project's page. What its
// callers use, and what another editor in its place has to have: `value`, the
// text as Markdown, read and set; an "input" event as it changes; "blur" when
// it is left; focus(); a keydown it does not take goes on to the page (Ctrl
// Enter sends, Esc leaves).
// It goes on with a list at Enter, and has Ctrl+B and Ctrl+I
export function longText(props) {
  const box = el("textarea", props); // written in place, with no box round it: not the kit's field
  box.addEventListener("keydown", (e) => {
    if (e.isComposing || e.altKey) return;
    const { value, selectionStart: a, selectionEnd: b } = box;
    const mark = (e.ctrlKey || e.metaKey) && !e.shiftKey && { b: "**", i: "*" }[e.key.toLowerCase()];
    const x = mark ? marked(value, a, b, mark) : e.key === "Enter" && !e.ctrlKey && !e.metaKey && !e.shiftKey && a === b ? nextItem(value, a) : null;
    if (x) { e.preventDefault(); put(box, x); }
  });
  return box;
}

// ---- drawn ----

const web = (url) => (/^https?:\/\//i.test(url.trim()) ? url.trim() : null);

// `text` as it reads; `open(url)`: a link pressed; `tick(text)`: a checklist
// mark pressed, with the text as it is then
export function written(text, { open, tick }) {
  const box = el("div", { className: "pj-written md", onclick: (e) => {
    const a = e.target.closest("a[href]");
    if (a) { e.preventDefault(); open(a.href); }
  } }, markdown(text, { typed: true, link: web }));
  for (const a of box.querySelectorAll("a[href]")) a.title = a.getAttribute("href");
  const marks = [...box.querySelectorAll("li.task > input")];
  // only where the page and the text agree on every mark is one pressed
  const at = tasks(text);
  if (tick && at.length === marks.length && marks.every((x, n) => x.checked === (text[at[n]] !== " "))) {
    marks.forEach((x, n) => { x.disabled = false; x.onchange = () => tick(ticked(text, n)); });
  }
  return box;
}

// a description: read until pressed, then typed in, and saved when left
export function description({ text, cls = "", open, save }) {
  const box = longText({ className: `pj-issue-desc ${cls}`.trim(), value: text, placeholder: "Add a description", ariaLabel: "Description" });
  const whole = el("div", { className: "pj-desc" });
  const fit = () => { box.style.height = "auto"; box.style.height = `${box.scrollHeight + 2}px`; };
  const change = (to) => { if (to !== text) { text = to; save(to); } };
  const read = () => {
    box.value = text;
    box.hidden = Boolean(text.trim());
    if (!box.hidden) { whole.replaceChildren(box); return; }
    const view = written(text, { open, tick: (to) => { change(to); read(); } });
    view.addEventListener("click", (e) => {
      // a link, a mark and words being picked are not a press on the text
      if (!e.target.closest("a, input") && !String(getSelection())) type();
    });
    whole.replaceChildren(view, el("c-iconbutton", { className: "pj-desc-pen", icon: "pen", label: "Edit description", size: "small", onclick: type }), box);
  };
  const type = () => { box.hidden = false; whole.replaceChildren(box); fit(); box.focus(); };
  box.addEventListener("input", fit);
  box.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); box.blur(); } });
  box.addEventListener("blur", () => { change(box.value); if (whole.isConnected) read(); });
  read();
  return whole;
}
