// The sign of a page: one of the person's own emoji (`own`, the page's copy of
// its picture), else its icon, else what kind it is
"use strict";

import { el, icon } from "../../kit/dom.js";
import { picture } from "../../shared/emoji/own.js";

// the copies read because the person has no such emoji: another's, or one gone from the list
const copies = new Map();
export const forget = () => copies.clear();

// `ask`: the app's `pages` command. The person's own is here already
export async function pictureOf(ask, file) {
  const mine = await picture(file.split("/").at(-1).replace(".png", "")).catch(() => null); // the page's is asked for next
  if (mine) return mine;
  if (!copies.has(file)) copies.set(file, ask({ do: "file_show", name: file }).then((r) => `data:${r.mime};base64,${r.base64}`).catch((e) => { copies.delete(file); throw e; }));
  return copies.get(file);
}

export const signs = (ask) => {
  // until its picture is there, and where there is none: the icon it stands beside
  const image = (n) => {
    const at = el("span", { className: "emoji", text: n.icon ?? "", ariaHidden: "true" });
    pictureOf(ask, n.own).then((src) => at.replaceChildren(el("img", { className: "ownemoji", src, alt: "", draggable: false })), () => { /* the icon is seen */ });
    return at;
  };
  return {
    image,
    sign: (n, size = 16) => (n?.own ? image(n) : n?.icon ? el("span", { className: "emoji", text: n.icon, ariaHidden: "true" }) : icon(!n ? "menu" : n.kind === "database" ? "all" : "file", size)),
    // what stands before a page's name where only words can: nothing for a picture
    word: (n) => (n.icon && !n.own ? `${n.icon} ` : "")
  };
};
