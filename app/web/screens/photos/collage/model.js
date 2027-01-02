// A collage in the window: what it is now, every step of it to go back to, and
// its keeping, which goes on by itself. What moves photos is asked of the
// device (commonty-photos-collage); what only sets something is set here.
"use strict";

import { ask as asked } from "./ask.js";
import { carried } from "./carry.js";

const REST = 700, MOST = 200;

// the same whoever wrote it: what is not set left out, as the device leaves it,
// and numbers as near as it keeps them
const plain = (x) => JSON.stringify(x, (_, v) => {
  if (typeof v === "number") return v ? Number(v.toPrecision(5)) : undefined;
  if (v === false || v === null || v === "" || (Array.isArray(v) && !v.length)) return undefined;
  return v && typeof v === "object" && !Array.isArray(v) ? Object.fromEntries(Object.keys(v).sort().map((k) => [k, v[k]])) : v;
});

// { id, collage } as the device gave it; `kept` true for one that is stored.
// `together`: one that others work on too, which has no picture in the library
export function held({ id, collage, kept }, { drawn, fail, ask = asked, together = false }) {
  let now = collage, at = 0, base = kept ? collage : null, stored = kept ? JSON.stringify(collage) : "";
  // each step with how many of others' changes (`theirs`) it has
  let theirs = [], steps = [{ text: JSON.stringify(collage), has: 0 }], due = 0, going = null, over = false, changed = false;
  const same = () => JSON.stringify(now) === stored;

  // kept a moment after the last change. Another device's changes come back
  // with the answer, joined with these
  async function save(look) {
    clearTimeout(due);
    due = 0;
    if (same() && !look) return;
    const sent = now, text = JSON.stringify(sent);
    const { collage: got } = await ask({ do: "collageSave", id, was: base, collage: sent });
    changed = true;
    if (now === sent) {
      now = base = got;
      stored = JSON.stringify(got);
      const more = others(got, sent);
      if (more) theirs.push([sent, got]);
      if (JSON.stringify(sent) === steps[at].text || more) steps[at] = { text: stored, has: theirs.length };
      if (!over && more) drawn(true);
    } else { base = sent; stored = text; }
  }
  const others = (a, b) => plain({ ...a, changed: 0, seen: 0 }) !== plain({ ...b, changed: 0, seen: 0 });
  const keep = (look) => (going = (going ?? Promise.resolve()).catch(() => {}).then(() => save(look))); // one that failed said so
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
      if (text === steps[at].text) return;
      steps.splice(++at, steps.length, { text, has: theirs.length });
      if (steps.length > MOST) { steps.shift(); at--; }
      soon();
    },
    go(way) {
      if (!steps[at + way]) return false;
      at += way;
      const s = steps[at];
      now = { ...JSON.parse(s.text), changed: now.changed, ...(now.seen ? { seen: now.seen } : {}) };
      if (s.has < theirs.length) {
        // an older one, from before somebody else's: theirs stays
        for (const [from, to] of theirs.slice(s.has)) now = carried(from, to, now);
        const put = now;
        asking = asking.catch(() => {}).then(() => ask({ do: "collageMend", collage: put })).then(({ collage: to }) => { // the one before said its own error
          if (now !== put) return;
          now = to;
          steps[at] = { text: JSON.stringify(now), has: theirs.length };
          drawn();
          soon();
        }).catch(fail);
        return true;
      }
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
    // what others did meanwhile, and nothing if something here is in hand
    look: () => (same() && !due ? keep(true) : Promise.resolve()),
    begin: soon, // one just made is kept without a change
    async flush() { await asking.catch(() => {}); await keep(); }, // what failed was said where it was asked
    // on the page once more, after the photo editor (collage.js, whole)
    again(page) { ({ drawn, fail } = page); over = changed = false; },
    // left: kept, and its picture in the library made anew
    async leave() {
      over = true;
      await it.flush();
      if (changed && !together) await ask({ do: "collageShow", id });
      return changed;
    },
  };
  return it;
}
