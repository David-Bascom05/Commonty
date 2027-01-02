// The editor's photo with its tools, as the device draws it (photos_look.rs):
// the same sums as the export's. One is asked for at a time and the newest
// next, so a slider is followed as fast as the device draws.
"use strict";

import { el } from "../../kit/dom.js";

// `ask(tools)` gives the address of the picture with them; `show(img)` has the
// next one, or null: as it was taken
export function looked(ask, show, fail) {
  let now = "", wanted = null, busy = false, over = false;
  async function go() {
    busy = true;
    while (wanted !== null && !over) {
      const key = wanted;
      wanted = null;
      try {
        const img = el("img", { alt: "", draggable: false, src: await ask(JSON.parse(key)) });
        await img.decode();
        // one that came late is shown while the hand still moves, unless all is off
        if (!over && now !== "") show(img);
      } catch (e) { if (!over && wanted === null) { fail(e); } }
    }
    busy = false;
  }
  return {
    // the edit's tools now: nothing is asked where they are the same
    want(tools) {
      const key = Object.keys(tools ?? {}).length ? JSON.stringify(tools) : "";
      if (key === now) return;
      now = key;
      if (!key) { wanted = null; show(null); return; }
      wanted = key;
      if (!busy) go();
    },
    get on() { return now !== ""; },
    leave() { over = true; },
  };
}
