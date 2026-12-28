// What's new and Report a bug (docs/design/monty.md, W9; docs/design/app.md).
// Neither sends anything: what's new is a file bundled with the app (like the
// licences), and the bug report is text the person reads, adds to and copies.
"use strict";

import { el } from "../../kit/dom.js";
import { status, fail, toast } from "../../app.js";
import { parseNotes, reportText } from "./about-text.js";

export const whatsNew = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const body = el("div", { className: "whatsnew-body" });
    fetch("whatsnew.txt").then((r) => r.text()).then((t) => {
      const n = parseNotes(t);
      body.replaceChildren(
        el("p", { text: n.version === status.version ? `Commonty ${status.version}` : `You have Commonty ${status.version}; these notes are for ${n.version}.` }),
        ...n.lines.map((l) => el("p", { text: l })));
    }, fail);
    return el("div", { className: "licences" }, el("h1", { className: "page-title", text: "What's new" }), body);
  },
};

export const bugReport = {
  frame: "app",
  service: "Settings",
  sub: true,
  render() {
    const system = navigator.userAgent;
    const what = el("textarea", { ariaLabel: "What went wrong", rows: 8, placeholder: "What went wrong, and what you were doing. Leave out anything private." });
    const shown = el("pre", { className: "licence-text" });
    const draw = () => { shown.textContent = reportText(status.version, system, what.value); };
    what.addEventListener("input", draw);
    draw();
    const copy = el("button", { type: "button", className: "c-btn primary", text: "Copy report", onclick: async () => {
      try { await navigator.clipboard.writeText(shown.textContent); toast("Report copied"); } catch { getSelection().selectAllChildren(shown); }
    } });
    return el("div", { className: "licences" },
      el("h1", { className: "page-title", text: "Report a bug" }),
      el("p", { text: "Nothing is sent from here. This is exactly what is copied: the version, your system and what you write. Paste it where you report problems." }),
      what, copy, shown);
  },
};

// the screens app.js opens by name
export const screens = {
  whatsNew,
  bugReport,
};
