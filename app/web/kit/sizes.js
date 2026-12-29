// The one place sizes are watched (.github/tests/test_web.py refuses a bare
// ResizeObserver elsewhere). The browser tells every watcher's sizes in one go
// before it draws. A size changed meanwhile, or an element first watched then,
// it may not be able to tell any more in that frame, which it reports as an
// error of the page ("ResizeObserver loop completed with undelivered
// notifications"), seldom and mostly on a busy machine. So nothing is done
// while sizes are told: `act(entries)` comes right after, once for all that was
// told by then, and a watch begins with a frame, where `act` comes before
// anything is drawn. Right after is a timer or the next frame, whichever is
// first: Ubuntu's WebKitGTK 2.52.6 lets a frame wait 20 to 500 ms, and for so
// long the page went on for the old size (2026-12-29). What `act` draws, it
// draws at once: a frame asked for in it comes later still. Of an entry only
// `target` is sure to be there.
// Before it is told, a press can come. Browsers find what is pressed by
// themselves; one that reckons with what `act` last measured (where in a
// photo, which page) asks for `press`: then `act` comes first, before any
// press, key or turn of the wheel, where a size is not the one last acted on.
//   const w = watchSizes(act, { press: true }); w.observe(e); w.unobserve(e); w.disconnect();
"use strict";

const measured = (e) => { const r = e.getBoundingClientRect(); return `${r.width} ${r.height} ${e.clientWidth} ${e.clientHeight}`; };

const PRESSES = ["pointerdown", "dblclick", "wheel", "gesturestart", "keydown"], FIRST = { capture: true, passive: true };

export function watchSizes(act, { press = false } = {}) {
  const told = new Map(), begin = new Set(), begun = new Map();
  const acted = new Map();   // for `press`: each one's size as last acted on
  let soon = 0, after = 0;
  const turn = () => { soon ||= requestAnimationFrame(frame); };
  const seen = new ResizeObserver((all) => {
    for (const e of all) {
      // the browser's first word of one is what `act` was called with already
      const was = begun.get(e.target);
      begun.delete(e.target);
      if (was === undefined || was !== measured(e.target)) told.set(e.target, e);
    }
    if (told.size) { turn(); after ||= setTimeout(acts); }
  });
  function frame() {
    soon = 0;
    for (const e of begin) {
      seen.observe(e);
      if (e.isConnected) { begun.set(e, measured(e)); told.set(e, { target: e }); }
    }
    begin.clear();
    acts();
  }
  function acts() {
    clearTimeout(after);
    after = 0;
    if (!begin.size) { cancelAnimationFrame(soon); soon = 0; }
    const all = [...told.values()];
    told.clear();
    if (press) for (const { target } of all) acted.set(target, measured(target));
    if (all.length) act(all);
  }
  function pressed() {
    for (const [e, was] of acted) {
      if (told.has(e) || !e.isConnected) continue;
      const is = measured(e);
      if (is !== was) { begun.set(e, is); told.set(e, { target: e }); }
    }
    if (told.size) acts();
  }
  const hear = (does) => { if (press) for (const p of PRESSES) window[does](p, pressed, FIRST); };
  const forget = (e) => { for (const m of [begin, begun, told, acted]) m.delete(e); };
  return {
    observe(e) { begin.add(e); turn(); hear("addEventListener"); },
    unobserve(e) { forget(e); seen.unobserve(e); },
    disconnect() { cancelAnimationFrame(soon); clearTimeout(after); soon = after = 0; for (const m of [told, begin, begun, acted]) m.clear(); seen.disconnect(); hear("removeEventListener"); },
  };
}
