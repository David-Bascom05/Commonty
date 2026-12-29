// All links to people without Commonty that this account has, whichever app
// made them, and how to end each (docs/design/links.md)
"use strict";

import { el } from "../../kit/dom.js";
import { go, fail, invoke, size, when } from "../../app.js";
import { about, ask, copyLink, endLink, linksWith, options } from "../../shared/links.js";
import { toast } from "../../kit/toast.js";

export const links = {
  frame: "app",
  service: "Files",
  render() {
    linksWith({ invoke, fail, size, when, go });
    const page = el("div", { className: "files-page links" });
    const body = el("div", {});
    let drawn = null;
    const draw = (view) => {
      const now = JSON.stringify(view.links);
      if (now === drawn) return;
      drawn = now;
      if (!view.links.length) { body.replaceChildren(el("c-empty", { icon: "link", title: "No links", line: "Copy link on a file, a folder or an album lets anyone open it in a browser." })); return; }
      body.replaceChildren(el("div", { className: "card rows" }, ...view.links.map((l) => {
        const row = el("c-row", { icon: { photos: "photos", music: "list", pages: "pages", passwords: "lock", movies: "film" }[l.app] ?? (l.from[0]?.endsWith("/") ? "folder" : "file"), title: l.title, meta: about(l),
          ...(l.state === "ending" || l.state === "opened" ? {} : { action: "End", action2: "Copy" }) });
        row.onaction = async () => { endLink(l, draw); };
        row.onaction2 = async () => { if (!await copyLink(l)) toast("The link could not be copied", { tone: "error" }); };
        if (l.state !== "ending" && l.state !== "opened") row.end = el("c-iconbutton", { icon: "gear", label: `Options of ${l.title}`, onclick: () => options(l, draw) });
        return row;
      })));
    };
    import("../../kit/empty.js");
    page.replaceChildren(
      el("div", { className: "files-top" }, el("h1", {},
        el("button", { type: "button", className: "up", text: "Files", onclick: () => go("files") }), // a part of the heading, as in Buckets
        el("span", { className: "sep", text: "/" }), el("span", { text: "Links" }))), body);
    const read = async () => {
      try { draw(await ask({ do: "list" })); } catch (e) {
        if (drawn === null) body.replaceChildren(el("c-empty", { failure: e, action: el("c-button", { label: "Try again", variant: "secondary", onclick: read }) }));
      }
    };
    read();
    const again = setInterval(() => { if (!page.isConnected) clearInterval(again); else if (drawn !== null) read(); }, 3000);
    return page;
  },
};
