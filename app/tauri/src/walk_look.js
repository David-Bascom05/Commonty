// When the walk looks at a step (walk.rs): as soon as the page is at rest
// and the step's check holds, not after a fixed time. The check must have
// been false first, before the act or once it began, or it would pass
// whatever the act did. One that holds all along says why (still): it is for
// what an act must leave as it is, and is looked at after SETTLE, the time
// what must not happen is given to happen.
//
// The page is at rest when no call to the app is unanswered, no timer of
// SETTLE or less is due, nothing is moving, and two frames have been drawn
// since. A page that never rests is looked at from SETTLE on. Two timers are no
// unrest, and once held every look at a playing film and at a photo grid for
// SETTLE: a clock that ticked before the act already, armed again by its own
// tick (setInterval was never counted either), and what gets the next screen
// ready and draws nothing (AHEAD), once it has done so for the first time.
{
  const SETTLE = 1400;
  const set = window.setTimeout.bind(window), clear = window.clearTimeout.bind(window);
  const AHEAD = ["readyMap"], ahead = new Set();
  const due = new Map();
  // the act looked at, counted; and the timer that is firing now, until its
  // callback and what waited for it have run
  let asked = 0, act = 0, begun = false, firing = null;
  window.setTimeout = (f, ms, ...args) => {
    if (typeof f !== "function" || ms > SETTLE) return set(f, ms, ...args);
    const timer = { ms: Number(ms) || 0, name: f.name, since: act, ticks: 0 };
    if (firing && timer.ms > 0 && firing.ms === timer.ms) { timer.since = firing.since; timer.ticks = firing.ticks + 1; firing = null; }
    const id = set((...a) => {
      due.delete(id);
      firing = timer;
      if (AHEAD.includes(f.name)) ahead.add(f.name);
      set(() => { if (firing === timer) firing = null; }, 0);
      f(...a);
    }, ms, ...args);
    due.set(id, timer);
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
  const waits = (t) => !ahead.has(t.name) && !(t.ticks > 0 && t.since < act);
  const busy = () => asked > 0 || [...due.values()].some(waits) || moving();

  // the layout check's (walk_layout.js): what a new size still has the page
  // do. The size watchers (kit/sizes.js) act a frame after they are told, which
  // two frames do not cover. Of the timers the short ones, but no clock: one of
  // 150 ms (Monty's, who finds a new place that long after every resize) held
  // every look up for nothing
  const sizing = new Set();
  window.requestAnimationFrame = (f) => {
    if (f.name !== "sizesTold") return raf(f);
    const id = raf((t) => { sizing.delete(id); f(t); });
    sizing.add(id);
    return id;
  };
  const drop = window.cancelAnimationFrame.bind(window);
  window.cancelAnimationFrame = (id) => { sizing.delete(id); drop(id); };
  window.__sizing = () => sizing.size > 0 || moving() || [...due.values()].some((t) => t.ms < 150 && waits(t));
  window.__unwrapped = { set, frame };

  const holds = (check) => {
    try { return [Boolean(check()), ""]; } catch (e) { return [false, String(e)]; }
  };
  const tell = (name, value) => core.invoke("set_setting", { name, value });

  // before the act, whether the check holds already; and again as the act's
  // last words, for one that begins by forgetting the last step's result
  const begin = () => { if (!begun) act++; begun = true; };
  window.__before = (check = window.__check) => {
    begin();
    window.__check = check;
    const note = window.__note;
    window.__heldBefore = holds(check)[0];
    window.__note = note;
  };

  window.__look = async (step, check, still, most) => {
    begin();
    begun = false;
    const t0 = Date.now(), e0 = window.__errors.length;
    const was = window.__heldBefore;
    let ok = false, why = "";
    for (;;) {
      const late = Date.now() - t0 >= SETTLE;
      if (late || !still) {
        // rest first, then the check: what the check sees is what stays
        let rest = !busy();
        if (rest && !late) { await frame(); await frame(); rest = !busy(); }
        if (rest || late) [ok, why] = holds(check);
        if (ok || Date.now() - t0 > most) break;
      }
      await new Promise((done) => set(done, 10));
    }
    const wrong = !ok ? "did not hold"
      : was && !still ? "held all along, whatever its act did: ask for what the act changes, or say why it holds (still)"
      : "";
    if (wrong) {
      const last = window.__errors.length > e0 ? window.__errors.at(-1) : why;
      window.__note = wrong + (window.__note ? ": " + window.__note : "") + (last ? "; last error: " + last : "") + ` (${step})`;
    }
    window.__steps.push([step, !wrong]);
    if (window.__note) { await tell("walk-note", String(window.__note)); window.__note = null; }
    tell("walk-step", { step, held: !wrong });
  };
}
