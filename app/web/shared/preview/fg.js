// A .fg file in the frame (open.js): its text in colour, its parameters beside
// it, and the files it names a press away.
"use strict";

import { el } from "../../kit/dom.js";
import { adopt } from "../../kit/style.js";
import { rows } from "../../kit/rows.js";
import { named } from "./read/fg.js";

adopt("preview-fg", `
.pv-fg { display: grid; grid-template-columns: minmax(0, 1fr) 300px; }
.pv-fg.alone { grid-template-columns: minmax(0, 1fr); }
.pv-fg .code { padding: 10px 0; overflow-x: auto; font: 13px/21px var(--mono); }
.pv-fg .line { display: flex; min-width: max-content; min-height: 21px; }
.pv-fg .line.at { background: var(--picked); }
.pv-fg .no { width: 56px; flex-shrink: 0; padding-right: 16px; text-align: right; color: var(--ink-4); user-select: none; }
.pv-fg .words { white-space: pre; padding-right: 16px; }
.pv-fg .k { color: var(--link); font-weight: 600; } .pv-fg .n { color: var(--wait-ink); } .pv-fg .c { color: var(--green); } .pv-fg .s { color: var(--warn-ink); } .pv-fg .f { color: var(--link); }
.pv-fg a.s { text-decoration: underline; text-underline-offset: 3px; }
.pv-params { max-height: 80vh; overflow: auto; position: sticky; top: 0; align-self: start; border-left: 1px solid var(--line); font-size: var(--t-sm); }
.pv-params h3 { margin: 0; padding: var(--s3) var(--s4) var(--s1); font: 600 var(--t-sm) var(--sans); color: var(--ink-3); overflow-wrap: anywhere; }
.pv-params button { display: grid; grid-template-columns: auto minmax(0, 1fr); gap: 0 var(--s3); width: 100%; min-height: 32px; padding: 6px var(--s4); border: 0; background: none; color: var(--ink); font: inherit; text-align: left; cursor: pointer; align-items: baseline; }
.pv-params button:hover { background: var(--panel); } .pv-params button:focus-visible { outline: 2px solid var(--focus); outline-offset: -2px; }
.pv-params .name { font: 600 13px var(--mono); } .pv-params .value { font: 13px var(--mono); color: var(--wait-ink); text-align: right; overflow-wrap: anywhere; }
.pv-params .note { grid-column: 1 / -1; color: var(--ink-4); }
@media (max-width: 860px) {
  .pv-fg { grid-template-columns: minmax(0, 1fr); }
  .pv-params { position: static; max-height: 240px; order: -1; border-left: 0; border-bottom: 1px solid var(--line); }
  .pv-params button { min-height: 44px; }
}
`);

export function make({ of, body, size, offer, root }) {
  let lines = [], marked = null;
  const code = el("div", { className: "code", tabIndex: 0, ariaLabel: of.name }), params = el("nav", { className: "pv-params", ariaLabel: "Parameters" });
  function word([kind, text]) {
    if (!kind) return text;
    const file = kind === "s" && of.link ? named(text, of.name) : null;
    return file ? el("a", { className: "s", href: of.link(file), text }) : el("span", { className: kind, text });
  }
  const drawn = new Map();
  const line = (i) => { const e = el("div", { className: "line" }, el("span", { className: "no", text: String(i + 1) }), el("span", { className: "words" }, lines[i].map(word))); drawn.set(i, e); return e; };
  function go(i) {
    const e = drawn.get(i);
    if (!e) return;
    marked?.classList.remove("at");
    marked = e;
    e.classList.add("at");
    e.scrollIntoView({ block: "center", inline: "start" });
  }
  return {
    heard(data) {
      lines = data.lines;
      const n = data.params.length;
      size.textContent = n ? `${data.kind}, ${n.toLocaleString("en")} ${n === 1 ? "parameter" : "parameters"}` : data.kind;
      let group;
      params.replaceChildren(...data.params.flatMap((p) => {
        const row = el("button", { type: "button", onclick: () => go(p.line) }, // a whole row: a name, its value and a note
          el("span", { className: "name", text: p.name }), el("span", { className: "value", text: p.value }), p.note ? el("span", { className: "note", text: p.note }) : null);
        if (p.of === group) return [row];
        group = p.of;
        return [el("h3", { text: group ?? "Shared" }), row];
      }));
      body.replaceChildren(el("div", { className: `pv-fg${n ? "" : " alone"}` }, code, n ? params : null));
      rows(code, lines.map((_, i) => i), line);
      root.view = {};
      offer([["now", "Code"]]);
      return "done";
    },
    show() { /* the one way there is */ },
    leave() { rows(code, [], line); lines = []; drawn.clear(); marked = null; code.replaceChildren(); params.replaceChildren(); },
  };
}
