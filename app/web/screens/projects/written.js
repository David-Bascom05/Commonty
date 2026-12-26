// What people write in Projects (a description, a comment, an update): kept as
// Markdown and written in the editor every app shares, with its "/" menu
"use strict";

import { el } from "../../kit/dom.js";
import { textEditor, textView } from "../../shared/editor/text.js";

// descriptions with words in them that are not saved yet: each saves its own
const unsaved = new Set();
// Saved at once: before the page is drawn anew, left or locked, as an editor
// taken out of the page does not say that it was left. Done when they are kept
export const settle = () => Promise.all([...unsaved].map((save) => save()));
document.addEventListener("visibilitychange", () => { if (document.hidden) settle(); });

// the text being written in (what its editor has open, a link's window say,
// belongs to it), and who waits for it to be left
let writing = null;
export const writingIn = (root) => (writing?.el.isConnected && root.contains(writing.el) ? writing : null);
export function forgetWritten() { unsaved.clear(); writing = null; }

// Every long text of Projects is written in this: a new issue's and an issue's
// description, a comment, one changed, an update, a project's page. Gives the
// editor's { el, value, focus }. A key it has no use for goes on to the page
// (Ctrl Enter sends, Esc leaves)
export function longText({ cls, small = true, onleave, ...o }) {
  const me = { el: null, left: [] };
  const text = textEditor({ small, ...o, onleave: (words) => {
    onleave?.(words);
    if (writing === me) writing = null;
    for (const f of me.left.splice(0)) f();
  } });
  me.el = text.el;
  text.el.addEventListener("focusin", () => { writing = me; });
  text.el.classList.add(...cls.split(" "));
  return text;
}

// `text` as it reads; `open(url)`: a link pressed
export function written(text, { open }) {
  const box = textView(text, { open });
  box.classList.add("pj-written");
  return box;
}

// a description: written where it stands, and saved when it is left
export function description({ text, cls = "", open, fail, save }) {
  let now = text;
  const keep = () => { unsaved.delete(keep); if (now === text) return null; text = now; return save(now); };
  const box = longText({ cls: `pj-desc ${cls}`.trim(), small: false, value: text, label: "Description", hint: "Add a description, or press / for commands", open, fail,
    onchange: (to) => { now = to; unsaved.add(keep); }, onleave: keep });
  box.el.addEventListener("keydown", (e) => { if (e.key === "Escape") { e.preventDefault(); e.stopPropagation(); document.activeElement.blur(); } });
  return box.el;
}
