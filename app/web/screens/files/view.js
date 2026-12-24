// One file open, in the viewer its kind has (kinds.js); the files beside it a
// key away
"use strict";

import { el, icon } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";
import { kindOf, ready, viewerOf } from "./kinds.js";

const base = (path) => path.slice(path.lastIndexOf("/") + 1);

export const file = {
  frame: "app",
  service: "Files",
  sub: true,
  placeholder: "Search files",
  onSearch(q) { go("files", q ? { view: "search", query: q } : {}); },
  render(p) {
    const among = p.among ?? [p.name];
    let name = p.name;
    const up = () => go("files", { ...(p.from ?? {}), sel: name });
    const title = el("span", { className: "name" });
    const count = el("span", { className: "count" });
    const stage = el("div", { className: "fv-stage", tabIndex: 0, autofocus: true });
    const act = (label, ic, f) => el("button", { type: "button", className: "fv-act", ariaLabel: label, title: label, onclick: f }, icon(ic, 20));
    const ask = (what) => () => invoke("files", { action: { do: what, names: [name], name } }).catch(fail);
    const step = (d) => { const to = among[among.indexOf(name) + d]; if (to) { name = to; show(); } };
    const prev = act("Previous", "back", () => step(-1)), next = act("Next", "back", () => step(1));
    prev.classList.add("prev"); next.classList.add("next");
    const outside = (n) => el("div", { className: "fv-other" }, icon("file", 40), el("b", { text: base(n) }), el("span", { text: kindOf(n, true) }),
      el("c-button", { label: "Open", size: "small", onclick: ask("openOutside") }));
    let stop = null;
    this.leave = () => stop?.();
    const show = () => {
      const n = name, kind = kindOf(n), i = among.indexOf(n);
      title.textContent = base(n);
      count.textContent = among.length > 1 ? `${i + 1} of ${among.length}` : "";
      prev.hidden = i <= 0; next.hidden = i >= among.length - 1;
      stage.className = `fv-stage ${kind}`;
      stop?.(); stop = null;
      const view = viewerOf(n);
      if (!view) { stage.replaceChildren(outside(n)); return; }
      stage.replaceChildren();
      const cannot = () => { if (name === n) stage.replaceChildren(outside(n)); };
      Promise.all([view(), ready()]).then(([f]) => (name === n ? f(stage, n, cannot) : null)).then((end) => { if (name === n) stop = end; else end?.(); }, cannot);
    };
    this.up = up;
    const page = el("div", { className: "fv", onkeydown: (e) => { if (e.key === "ArrowRight") step(1); else if (e.key === "ArrowLeft") step(-1); else if (e.key === "Escape") up(); } },
      el("div", { className: "fv-bar" }, act("Back", "back", up), title, count, el("span", { className: "grow" }),
        act("Star", "star", ask("star")), act("Share", "invite", ask("share")), act("Download", "download", ask("download")), act("Delete", "trash", ask("delete"))),
      el("div", { className: "fv-mid" }, stage, prev, next));
    show();
    return page;
  },
  back() { this.up?.(); return true; },
};
