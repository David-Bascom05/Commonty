// Choosing a font, in any app (docs/design/app.md, Fonts): each name in its own
// letters, the ones used last first, then those that have the letters of `text`
"use strict";

import { el } from "../../kit/dom.js";
import { picker } from "../../kit/picker.js";
import { addFont, face, fetched, fonts, holds } from "./fonts.js";

const KINDS = { own: "Yours", sans: "Plain", serif: "Serif", rounded: "Rounded", condensed: "Condensed", typewriter: "Typewriter", handwriting: "Handwriting", brush: "Brush", poster: "Poster", comic: "Comic" };
const ADD = "add";
// the last used, this window's
let recent = [];
export const usedFont = (id) => { recent = [id, ...recent.filter((x) => x !== id)].slice(0, 5); };

const size = (bytes) => `${Math.max(1, Math.round(bytes / 1e6))} MB`;

// the lines of the list; the words of one are drawn in itself once it is seen
export function lines(all, text = "", last = recent) {
  const most = Math.max(0, ...all.map((f) => holds(f, text)));
  const line = (f, group) => ({
    value: f.id, label: f.name, group, hint: f.here ? "" : size(f.bytes),
    drawn: f.here ? (e) => face(f.id, Math.min(f.weights[1], Math.max(400, f.weights[0]))).then((css) => { e.style.fontFamily = `"${css}", var(--sans)`; }, () => { /* its name stays in the app's own letters */ }) : null,
  });
  const order = Object.keys(KINDS), by = (a, b) => order.indexOf(a.kind) - order.indexOf(b.kind);
  const fits = (f) => most === 0 || f.kind === "own" || holds(f, text) === most;
  const near = last.map((id) => all.find((f) => f.id === id)).filter(Boolean);
  const rest = all.filter((f) => !near.includes(f)).sort(by);
  return [...near.map((f) => line(f, "Recent")), ...rest.filter(fits).map((f) => line(f, KINDS[f.kind])), ...rest.filter((f) => !fits(f)).map((f) => line(f, "Without some of these letters")),
    { value: ADD, label: "Add a font file…", icon: "plus", group: " " }];
}

// onpick(id): a font that is here now. oncoming(name): a large one is on its way; fail(e)
export function pickFont(button, { value, text = "", onpick, oncoming = null, fail }) {
  return picker(button, {
    label: "Font", value, wide: 300, items: fonts().then((all) => lines(all, text)),
    onpick: async (id) => {
      try {
        if (id === ADD) id = await added();
        if (!id) return;
        const f = (await fonts()).find((x) => x.id === id);
        if (f && !f.here) { oncoming?.(f.name); await fetched(id); }
        usedFont(id);
        onpick(id);
      } catch (e) { fail(e); }
    },
  });
}

// a file of the person's, read by the device first; null when none was picked
function added() {
  return new Promise((done, wrong) => {
    const file = el("input", { type: "file", accept: ".ttf,.otf,font/ttf,font/otf" }); // never on the page: the system's own question
    file.addEventListener("cancel", () => done(null));
    file.addEventListener("change", async () => { try { const f = file.files[0]; done(f ? (await addFont(new Uint8Array(await f.arrayBuffer()))).id : null); } catch (e) { wrong(e); } });
    file.click();
  });
}
