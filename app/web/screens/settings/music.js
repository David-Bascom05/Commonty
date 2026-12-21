// Settings, Music (docs/design/music.md): one column inside Commonty's
// Settings, with a way back to Music. What is here is what Music does now:
// the small copies Import makes, and what this device holds.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, go, fail } from "../../app.js";

const ask = (action) => invoke("music", { action });

function section(title, body) {
  return el("section", { className: "sect" }, el("h2", { text: title }), body);
}

function toggle(label, on, change) {
  const t = el("c-toggle", { label, checked: on });
  t.addEventListener("change", (e) => change(e.detail));
  return t;
}

export function musicTab() {
  const body = el("div", { className: "tab music-tab" }, el("div", { className: "empty", text: "Loading…" }));
  ask({ do: "prefs" }).then((p) => {
    const save = (change) => ask({ do: "prefs", ...change }).catch(fail);
    body.replaceChildren(
      el("button", { type: "button", className: "link-back", onclick: () => go("music"), text: "← Back to Music" }),
      section("Import", el("div", { className: "card rows" },
        el("c-row", { icon: "music", title: "Make a small copy of each song", meta: "A smaller Ogg Opus copy for phones and mobile data; the original is always kept",
          end: toggle("Make a small copy of each song", p.smallCopies !== false, (on) => save({ smallCopies: on })) }))),
      section("In your library", el("div", { className: "card rows" },
        el("c-row", { icon: "folder", title: "Songs", meta: `${p.songs} song${p.songs === 1 ? "" : "s"}${p.trash ? `, ${p.trash} in Trash for 30 days` : ""}` }))));
  }).catch((e) => { body.replaceChildren(el("div", { className: "empty", text: "Music could not be read" })); fail(e); });
  return body;
}
