// What is selected in a photo, kept as a sticker (docs/design/photos.md,
// Markup: the spec): looked at first, with an outline if wanted. The device
// cuts it out (photos_cutout.rs); it is among the person's stickers then, for
// Markup and collages.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke, toast } from "../../app.js";
import { forgetStickers, popover } from "./pieces.js";

const OUTLINE = "#FFFFFF"; // the sticker's own colour, as in a printed one

// the button for what is selected now, `selection`
export function cutoutButton(ed, selection) {
  const ask = (more) => invoke("photos", { action: { do: "stickerCut", id: ed.id, selection, recipe: ed.recipe, outline: outlined ? OUTLINE : null, ...more } });
  let outlined = false;
  const look = el("img", { alt: "The sticker" });
  const line = el("div", { className: "pc-line" }, el("span", { text: "Outline" }), el("c-toggle", { label: "Outline", onchange: (e) => { outlined = e.detail; show(); } }));
  const keep = el("c-button", { label: "Keep sticker", size: "small", onclick: async () => {
    keep.disabled = true;
    try { await ask({}); } catch (e) { keep.disabled = false; ed.wrong(e); return; }
    forgetStickers();
    box?.close();
    toast("Kept with your stickers.");
  } });
  let box = null, turn = 0;
  async function show() {
    const mine = ++turn;
    try {
      const { png } = await ask({ look: true });
      if (mine === turn) Object.assign(look, { src: `data:image/png;base64,${png}` });
    } catch (e) { if (mine === turn) { box?.close(); ed.wrong(e); } }
  }
  const button = el("c-button", { label: "Sticker", icon: "smile", size: "small", variant: "secondary", onclick: async () => {
    show();
    box = await popover(button, { label: "Sticker", side: "top", className: "pc-cut", body: [el("div", { className: "pc-cut-look" }, look), line, keep], onclose: () => { turn++; } });
  } });
  return button;
}
