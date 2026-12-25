// A file shown as what it is: the one door to the viewers, for every app that
// holds files (docs/design/previews.md). An app hands it a file's name, size
// and a way to its bytes, and what it would show without a viewer. Small, as
// it is read when the app starts: the viewers come with the first file.
"use strict";

import { el } from "../../kit/dom.js";

// a name's ending, and how it is shown
const KINDS = { stl: "stl", "3mf": "3mf" };
export const kindOf = (name) => KINDS[/\.([a-z0-9_]+)$/i.exec(name)?.[1].toLowerCase()] ?? null;

// The last few, by what they show: a page drawn again gets the same one back,
// turned as it was left
const kept = new Map();
const KEEP = 1000; // ms without a place on the page

class Preview extends HTMLElement {
  connectedCallback() {
    clearTimeout(this.leaving);
    if (this.begun) return;
    this.begun = true;
    this.append(el("div", { className: "pv-wait", text: "Loading…" }));
    import("./open.js").then((m) => { if (!this.over) this.leave = m.open(this, this.of); })
      .catch((e) => { console.error("preview:", e); this.replaceChildren(...[this.of.plain?.()].filter(Boolean)); });
  }
  disconnectedCallback() {
    this.leaving = setTimeout(() => { this.over = true; kept.delete(this.key); this.leave?.(); this.replaceChildren(); }, KEEP);
  }
}
customElements.define("c-preview", Preview);

function one(key, of) {
  const had = kept.get(key);
  if (had && !had.over) return had;
  const p = document.createElement("c-preview");
  Object.assign(p, { key, of });
  kept.set(key, p);
  // one shown by nobody is let go of too
  p.leaving = setTimeout(() => { if (!p.isConnected && !p.begun) kept.delete(key); }, KEEP);
  return p;
}

// `id` says which bytes these are (a hash); `bytes()` answers an ArrayBuffer,
// or base64 as a string; `plain()` makes the element shown for its text, and
// `text` says there is one. null: no viewer for this
export function preview({ id, name, size, text, bytes, plain }) {
  const kind = kindOf(name);
  return kind ? one(`${id} ${name}`, { kind, name, size, text, now: bytes, plain }) : null;
}

// a change of a file: `old` and `now` are the ways to its bytes, null where
// there was none, `from` its name before where that was another
export function changed({ id, name, from, text, old, now, plain }) {
  const kind = kindOf(name);
  return kind && (old || now) ? one(`${id} ${name}`, { kind, name, text, change: true, path: from && from !== name ? `${from} → ${name}` : name, old, now, plain }) : null;
}
