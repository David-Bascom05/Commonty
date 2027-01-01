// A collage in the window: what it is now, every step of it to go back to, and
// its keeping, which goes on by itself. What moves photos is asked of the
// device (commonty-photos-collage); what only sets something is set here.
"use strict";

const ask = (action) => window.__TAURI__.core.invoke("photos", { action });
const REST = 700, MOST = 200;

// the same whoever wrote it: what is not set left out, as the device leaves it,
// and numbers as near as it keeps them
const plain = (x) => JSON.stringify(x, (_, v) => {
  if (typeof v === "number") return v ? Number(v.toPrecision(5)) : undefined;
  if (v === false || v === null || v === "" || (Array.isArray(v) && !v.length)) return undefined;
  return v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, v[k]])) : v;
});

// { id, collage } as the device gave it; `kept` true for one that is stored
export function held({ id, collage, kept }, { drawn, fail }) {
  let now = collage, at = 0, base = kept ? collage : null, stored = kept ? JSON.stringify(collage) : "";
  let steps = [JSON.stringify(collage)], due = 0, going = null, over = false, changed = false;
  const same = () => JSON.stringify(now) === stored;

  // kept a moment after the last change. Another device's changes come back
  // with the answer, joined with these
  async function save() {
    clearTimeout(due);
    due = 0;
    if (same()) return;
    const sent = now, text = JSON.stringify(sent);
    const { collage: got } = await ask({ do: "collageSave", id, was: base, collage: sent });
    changed = true;
    if (now === sent) { now = base = got; stored = JSON.stringify(got); steps[at] = stored; if (!over && others(got, sent)) drawn(true); } else { base = sent; stored = text; }
  }
  const others = (a, b) => plain({ ...a, changed: 0 }) !== plain({ ...b, changed: 0 });
  const keep = () => (going = (going ?? Promise.resolve()).then(save));
  const soon = () => { clearTimeout(due); due = setTimeout(() => keep().catch(fail), REST); };
  let asking = Promise.resolve();

  const it = {
    id,
    get now() { return now; },
    get canUndo() { return at > 0; },
    get canRedo() { return at < steps.length - 1; },
    // `f` changes a copy; `step` false while something is still in hand
    set(f, step = true) {
      const to = structuredClone(now);
      f(to);
      now = to;
      if (step) it.step();
    },
    step() {
      const text = JSON.stringify(now);
      if (text === steps[at]) return;
      steps.splice(++at, steps.length, text);
      if (steps.length > MOST) { steps.shift(); at--; }
      soon();
    },
    go(way) {
      if (!steps[at + way]) return false;
      at += way;
      now = { ...JSON.parse(steps[at]), changed: now.changed };
      soon();
      return true;
    },
    // one of the device's changes, in turn; `ids` the photos it brings
    change(change, ids) {
      return (asking = asking.catch(() => {}).then(async () => { // the one before said its own error
        // what was set while it was asked is there too: asked again with it
        let from, to;
        do { from = now; to = (await ask({ do: "collageChange", collage: from, change, ids })).collage; } while (from !== now);
        now = to;
        it.step();
        drawn();
        return to;
      }));
    },
    begin: soon, // one just made is kept without a change
    async flush() { await asking.catch(() => {}); await keep(); }, // what failed was said where it was asked
    // left: kept, and its picture in the library made anew
    async leave() {
      over = true;
      await it.flush();
      if (changed) await ask({ do: "collageShow", id });
      return changed;
    },
  };
  return it;
}
