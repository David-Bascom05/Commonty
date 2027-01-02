// Sharing one's own album: with whom, and what becomes of it, before
// anything happens (docs/design/photos-everyday.md).
"use strict";

import "../../kit/choice.js";
import "../../kit/button.js";
import { el } from "../../kit/dom.js";
import { popup } from "../../kit/popup.js";

// what of an album (`chosen`: its cover was) does not go with it: nothing but its name and photos does
export function staysBehind({ about, chosen, manual }) {
  const all = [about && "description", chosen && "cover", manual && "order"].filter(Boolean);
  if (!all.length) return "";
  const said = all.length === 1 ? all[0] : `${all.slice(0, -1).join(", ")} and ${all.at(-1)}`;
  return ` Its ${said} ${all.length === 1 ? "stays" : "stay"} behind.`;
}

// `orgs`: [{ id, title }]; `share(org)` once it is pressed
export function shareBox(album, orgs, share) {
  const who = el("c-choice", { options: orgs.map((o) => ({ value: o.id, label: o.title })), value: orgs[0].id });
  const p = popup({ title: `Share “${album.name}”`, className: "small", body: el("div", { className: "ph-share-box" }, who,
    el("p", { text: `The album moves there.${staysBehind(album)}` }),
    el("div", { className: "ph-share-do" }, el("c-button", { label: "Share", icon: "invite", onclick: () => { p.close(); share(orgs.find((o) => o.id === who.value)); } }))) });
}
