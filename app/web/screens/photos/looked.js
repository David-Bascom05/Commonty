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

// `ask(edit, laid)` gives the address of the picture with its tools; `show(img)` has the
// next one, or null: as it was taken
export function looked(ask, show, fail) {
  let now = "", wanted = null, busy = false, over = false;
  async function go() {
    busy = true;
    while (wanted !== null && !over) {
      const key = wanted;
      wanted = null;
      try {
        const { edit, over: laid } = JSON.parse(key);
        const img = el("img", { alt: "", draggable: false, src: await ask(edit, laid) });
        await img.decode();
        // one that came late is shown while the hand still moves, unless all is off
        if (!over && now !== "") show(img);
      } catch (e) { if (!over && wanted === null) { fail(e); } }
    }
    busy = false;
  }
  return {
    // what of the edit is drawn now: nothing is asked where it is the same.
    // `laid`: what the device lays over it, { lost: true } or { mask: n }
    want(edit, laid = null) {
      const key = laid || Object.keys(edit ?? {}).length ? JSON.stringify({ edit: edit ?? {}, over: laid }) : "";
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
