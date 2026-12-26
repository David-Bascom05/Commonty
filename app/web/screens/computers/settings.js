// Computers' own settings, opened from Computers: where Open terminal opens
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail, refresh, settingsWrite, status } from "../../app.js";

// the app's own terminal is on Linux and Mac (docs/design/terminal.md)
export const hasSettings = () => !status?.canScan && !/Win/.test(navigator.platform);

export const computersSettings = {
  frame: "app",
  service: "Computers",
  sub: true,
  search: false,
  render() {
    const where = el("c-select", { bare: true, size: "small", label: "Open terminal in", value: status.settings.terminalHere ? "here" : "own",
      options: [{ value: "own", label: "A window on the desktop" }, { value: "here", label: "The app" }],
      onchange: async () => {
        try { await settingsWrite(() => invoke("set_setting", { name: "terminalHere", value: where.value === "here" })); }
        catch (e) { fail(e); }
        await refresh();
        where.value = status.settings.terminalHere ? "here" : "own";
      } });
    return el("div", { className: "cp-page" }, el("div", { className: "cp-settings" },
      el("div", {}, el("c-button", { label: "Computers", icon: "back", variant: "quiet", size: "small", onclick: () => go("computers") })),
      el("h1", { text: "Computers settings" }),
      el("section", { className: "sect" }, el("h2", { text: "Terminal" }),
        el("div", { className: "card rows" }, el("c-row", { icon: "terminal", title: "Open terminal in", end: where })))));
  },
  back() { go("computers"); return true; },
};
