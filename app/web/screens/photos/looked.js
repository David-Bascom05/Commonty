// The editor's photo with its tools, as the device draws it (photos_look.rs):
// the same sums as the export's. One is asked for at a time and the newest
// next, so a slider is followed as fast as the device draws.
"use strict";

import { el } from "../../kit/dom.js";

// The newest of what is asked, one at a time: `ask(what)` is awaited, and
// `show(answer)` has it unless it was all let go
export function newest(ask, show, fail) {
  let next = null, busy = false, over = false;
  async function go() {
    busy = true;
    while (next && !over) {
      const [what] = next;
      next = null;
      try { const got = await ask(what); if (!over) show(got, !next); } catch (e) { if (!over && !next) fail(e); }
    }
    busy = false;
  }
  return { want(what) { next = [what]; if (!busy) go(); }, leave() { over = true; } };
}

// `ask(tools, laid)` gives the address of the picture with them; `show(img)` has the
// next one, or null: as it was taken
export function looked(ask, show, fail) {
  let now = "", wanted = null, busy = false, over = false;
  async function go() {
    busy = true;
    while (wanted !== null && !over) {
      const key = wanted;
      wanted = null;
      try {
        const { tools, over: laid } = JSON.parse(key);
        const img = el("img", { alt: "", draggable: false, src: await ask(tools, laid) });
        await img.decode();
        // one that came late is shown while the hand still moves, unless all is off
        if (!over && now !== "") show(img);
      } catch (e) { if (!over && wanted === null) { fail(e); } }
    }
    busy = false;
  }
  return {
    // the edit's tools now: nothing is asked where they are the same. `laid`:
    // what the device lays over it, { lost: true } or { mask: n }
    want(tools, laid = null) {
      const key = laid || Object.keys(tools ?? {}).length ? JSON.stringify({ tools: tools ?? {}, over: laid }) : "";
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
