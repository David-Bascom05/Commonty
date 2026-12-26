// When the walk looks at a step (walk.rs): as soon as the page is at rest
// and the step's check holds, not after a fixed time. The check must have
// been false first, before the act or once it began, or it would pass
// whatever the act did. One that holds all along says why (still): it is for
// what an act must leave as it is, and is looked at after SETTLE, the time
// what must not happen is given to happen. The steps of a section that is
// not stepped yet (walk.rs, UNSTEPPED) are looked at then too.
//
// The page is at rest when no call to the app is unanswered, no timer of
// SETTLE or less is due, nothing is moving, and two frames have been drawn
// since. A page that never rests (a film, a clock) is looked at from SETTLE on.
{
  const SETTLE = 1400;
  const set = window.setTimeout.bind(window), clear = window.clearTimeout.bind(window);
  const due = new Map();
  let asked = 0;
  window.setTimeout = (f, ms, ...args) => {
    if (typeof f !== "function" || ms > SETTLE) return set(f, ms, ...args);
    const id = set((...a) => { due.delete(id); f(...a); }, ms, ...args);
    due.set(id, Number(ms) || 0);
    return id;
  };
  window.clearTimeout = (id) => { due.delete(id); clear(id); };
  const core = window.__TAURI__.core;
  window.__TAURI__.core = { ...core, invoke(...a) {
    asked++;
    return core.invoke(...a).finally(() => { asked--; });
  } };
  // its own: a step takes the page's frames away (GamesCoversNoFrames)
  const raf = window.requestAnimationFrame.bind(window);
  const frame = () => new Promise((done) => raf(done));
  const moving = () => document.getAnimations().some((a) => a.playState === "running" && a.effect?.getComputedTiming().endTime - a.currentTime <= SETTLE);
  const busy = () => asked > 0 || due.size > 0 || moving();

  // the layout check's (walk_layout.js): the timers that end within the
  // 150 ms it waits at the most. One of 150 ms (Monty's, who finds a new
  // place that long after every resize) never does, and held every look up
  // to the end for nothing
  window.__shortDue = () => [...due.values()].some((ms) => ms < 150);
  window.__unwrapped = { set, frame };

  const holds = (check) => {
    try { return [Boolean(check()), ""]; } catch (e) { return [false, String(e)]; }
  };
  const tell = (name, value) => core.invoke("set_setting", { name, value });

  // before the act, whether the check holds already; and again as the act's
  // last words, for one that begins by forgetting the last step's result
  window.__before = (check = window.__check) => {
    window.__check = check;
    const note = window.__note;
    window.__heldBefore = holds(check)[0];
    window.__note = note;
  };

  window.__look = async (step, check, still, unstepped, most) => {
    const t0 = Date.now(), e0 = window.__errors.length;
    const was = window.__heldBefore;
    let ok = false, why = "";
    for (;;) {
      const late = Date.now() - t0 >= SETTLE;
      if (late || !(still || unstepped)) {
        // rest first, then the check: what the check sees is what stays
        let rest = !busy();
        if (rest && !late) { await frame(); await frame(); rest = !busy(); }
        if (rest || late) [ok, why] = holds(check);
        if (ok || Date.now() - t0 > most) break;
      }
      // often while it is short; a long step measures, and is left in peace
      await new Promise((done) => set(done, late ? 100 : 10));
    }
    const wrong = !ok ? "did not hold"
      : was && !still && !unstepped ? "held all along, whatever its act did: ask for what the act changes, or say why it holds (still)"
      : "";
    if (wrong) {
      const last = window.__errors.length > e0 ? window.__errors.at(-1) : why;
      window.__note = wrong + (window.__note ? ": " + window.__note : "") + (last ? "; last error: " + last : "");
    }
    // a section not stepped yet (walk.rs, UNSTEPPED): said, not failed
    if (!wrong && was && !still && unstepped) window.__note = "held before its act" + (window.__note ? ": " + window.__note : "");
    window.__steps.push([step, !wrong]);
    if (window.__note) { await tell("walk-note", String(window.__note)); window.__note = null; }
    tell("walk-step", { step, held: !wrong });
  };
}
