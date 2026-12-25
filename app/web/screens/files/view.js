// One file open, in the viewer its kind has (kinds.js); the files beside it a
// key away
"use strict";

import { el, icon } from "../../kit/dom.js";
import { go } from "../../app.js";
import { kindOf, viewerOf } from "./kinds.js";
import { base, remove, spaceKey } from "./store.js";

export const file = {
  frame: "app",
  service: "Files",
  sub: true,
  placeholder: "Search files",
  onSearch(q) { go("files", q ? { view: "search", query: q } : {}); },
  render(p) {
    const among = p.among ?? [{ name: p.name, namespace: p.namespace }];
    let at = Math.max(0, among.findIndex((t) => t.name === p.name && (t.namespace ?? null) === (p.namespace ?? null)));
    const folder = p.name.includes("/") ? p.name.slice(0, p.name.lastIndexOf("/")) : "";
    const up = () => go("files", { ...(p.from ?? { folder }), sel: among[at]?.name });
    const title = el("span", { className: "name" });
    const count = el("span", { className: "count" });
    const stage = el("div", { className: "fv-stage", tabIndex: 0, autofocus: true });
    const act = (label, ic, f) => el("button", { type: "button", className: "fv-act", ariaLabel: label, title: label, onclick: f }, icon(ic, 20));
    const step = (d) => { if (among[at + d]) { at += d; show(); } };
    const prev = act("Previous", "back", () => step(-1)), next = act("Next", "back", () => step(1));
    prev.classList.add("prev"); next.classList.add("next");
    const none = (t) => el("div", { className: "fv-other" }, icon("file", 40), el("b", { text: base(t.name) }), el("span", { text: kindOf(t.name, true) }));
    let stop = null, turn = 0;
    this.leave = () => { turn++; stop?.(); stop = null; };
    const show = () => {
      this.leave();
      const t = among[at], mine = turn;
      title.textContent = title.title = base(t.name);
      count.textContent = among.length > 1 ? `${at + 1} of ${among.length}` : "";
      prev.hidden = at <= 0; next.hidden = at >= among.length - 1;
      stage.className = `fv-stage ${kindOf(t.name)}`;
      stage.replaceChildren();
      const cannot = () => { if (mine === turn) stage.replaceChildren(none(t)); };
      const view = viewerOf(t.name);
      if (!view) { cannot(); return; }
      // drawn into a box of its own: one that comes late is in no page
      const box = el("div", { className: "fv-box" });
      stage.replaceChildren(box);
      view().then((f) => f(box, t, cannot)).then((end) => { if (mine === turn) stop = end; else end?.(); }, cannot);
    };
    const drop = () => { const t = among[at]; among.splice(at, 1); at = Math.min(at, among.length - 1); remove([t]); up(); };
    this.up = up;
    const page = el("div", { className: "fv", onkeydown: (e) => {
      if (e.key === "ArrowRight") step(1); else if (e.key === "ArrowLeft") step(-1); else if (e.key === "Escape") up();
      else if (e.key === "Delete" && !spaceKey()) drop();
    } },
      el("div", { className: "fv-bar" }, act("Back", "back", up), title, count, el("span", { className: "grow" }), spaceKey() ? null : act("Delete", "trash", drop)),
      el("div", { className: "fv-mid" }, stage, prev, next));
    show();
    return page;
  },
  back() { this.up?.(); return true; },
};
