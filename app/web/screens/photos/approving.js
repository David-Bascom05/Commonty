// An approval of groups of photos (docs/design/photos-similar.md): given to the
// device some groups at a time, which is one thing to the person and one Undo.
"use strict";

import { el } from "../../kit/dom.js";
import { invoke } from "../../app.js";
import { offered } from "./choices.js";

const ask = (what, more) => invoke("photos", { action: { do: what, ...more } });
// photos that go in one request, so that the library is never held for long
const AT_ONCE = 60;

// `groups` of choices.js's `approval`; `told(so many)` as it goes on. Answers
// the photos that went, the groups that were another by now (`changed`, as
// their `of`), what stopped it, and `undo()`. Groups after that were not touched
export async function approve(groups, told = () => {}) {
  const did = [], went = [], changed = new Set();
  let stopped = null;
  for (let i = 0; i < groups.length && !stopped;) {
    const some = [];
    for (let n = 0; i < groups.length && (!some.length || n + groups[i].go.length <= AT_ONCE); n += groups[i++].go.length) some.push(groups[i]);
    told(went.length);
    try {
      const r = await ask("compareApprove", { groups: some });
      did.push(r);
      went.push(...r.went);
      for (const n of r.changed) changed.add(some[n].of);
      stopped = r.stopped;
    } catch (e) { stopped = e; }
  }
  // the last first, as it was done
  const undo = async () => { for (const r of did.reverse()) if (r.went.length || r.gave?.length) await ask("compareUndo", { at: r.at, ids: r.went, gave: r.gave }); };
  return { went, changed: [...changed], stopped, undo };
}

// Groups of Clean up that were gone through, as what is kept of each: not
// offered again. With `on` false they are
export async function went(groups, on = true) {
  const some = groups.filter((ids) => ids.length > 1);
  if (some.length) await ask("cleanSeen", { groups: some, on });
}

// What those kept would get of those that go, to be ticked off before the
// approval; nothing where they lack nothing
export function giving() {
  const box = el("c-check", { label: "", checked: true }), root = el("div", { className: "ph-clean-give" }, box);
  root.hidden = true;
  const n = (x, one) => (x ? `${x.toLocaleString()} ${x === 1 ? one : `${one}s`}` : "");
  return {
    root,
    get wanted() { return !root.hidden && box.checked; },
    draw(choices, groups, facts, which) {
      const o = offered(choices, groups, facts, which);
      const lacks = [n(o.places, "place"), n(o.captions, "caption"), n(o.albums, "album")].filter(Boolean);
      root.hidden = !lacks.length;
      const label = `Give the ones kept what they lack: ${lacks.join(", ")}`;
      if (lacks.length && box.label !== label) box.label = label;
    },
  };
}
