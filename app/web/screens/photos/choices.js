// What is kept of groups of photos (docs/design/photos.md, Similar photos and
// comparing): the marks, which photos are beside each other, what comes after
// each answer, and every step taken back. And what is said of each: only what
// differs. No page in here.
"use strict";

// `groups`: [{ ids, best, go }], `best` the one thought best, if one is, `go`
// those marked to go beforehand, if any are. `shows`:
// how many stand side by side. A photo is kept, goes, or has no mark yet; one
// without is kept.
export function choosing(groups, shows = 2) {
  const marks = groups.map((g) => new Map((g.go ?? []).map((id) => [id, "go"]))); // id -> "keep" | "go"
  let at = 0, slots = [], focus = 0, over = false, back = [];
  const here = () => groups[at];
  const open = () => here().ids.filter((id) => !marks[at].has(id));
  // at a group's beginning: the one thought best first, the others after it
  function enter(n) {
    at = n;
    over = false;
    const { ids, best } = here();
    const order = ids.includes(best) ? [best, ...ids.filter((id) => id !== best)] : ids;
    const first = [...order.filter((id) => !marks[n].has(id)), ...order.filter((id) => marks[n].has(id))].slice(0, shows);
    slots = order.filter((id) => first.includes(id));
    focus = Math.max(0, slots.findIndex((id) => !marks[n].has(id)));
  }
  const ahead = () => { if (at + 1 < groups.length) enter(at + 1); else over = true; };
  const step = (change) => {
    back.push({ at, slots: [...slots], focus, over, marks: new Map(marks[at]) });
    change();
  };
  // the next without a mark after this one, in the group's order
  const after = (id) => {
    const { ids } = here(), from = ids.indexOf(id);
    return [...ids.slice(from + 1), ...ids.slice(0, from)].find((i) => !marks[at].has(i) && !slots.includes(i));
  };
  // what is looked at once the one in `focus` has its mark
  function follow(what) {
    const next = after(slots[focus]);
    const beside = slots.map((_, n) => (focus + n) % slots.length).find((n) => !marks[at].has(slots[n]));
    // the one that goes gives its place to the next
    if (what === "go" && next) { slots[focus] = next; return; }
    if (beside !== undefined) { focus = beside; return; }
    if (!next) { ahead(); return; }
    // the one just kept stays to be compared with, where there is room
    const gone = slots.findIndex((id) => marks[at].get(id) === "go");
    if (gone >= 0) focus = gone; else if (slots.length > 1) focus = (focus + 1) % slots.length;
    slots[focus] = next;
  }
  const api = {
    get group() { return here(); },
    get at() { return at; },
    get slots() { return slots; },
    get focus() { return focus; },
    get focused() { return slots[focus]; },
    // all groups gone through
    get over() { return over; },
    get shows() { return shows; },
    get marked() { return back.length > 0; },
    mark: (id, n = at) => marks[n].get(id) ?? null,
    say(what, slot = focus) { step(() => { focus = slot; marks[at].set(slots[slot], what); follow(what); }); },
    // this one alone is kept, or all, or the one thought best
    only(id = slots[focus]) { step(() => { for (const i of here().ids) marks[at].set(i, i === id ? "keep" : "go"); ahead(); }); },
    all() { step(() => { for (const i of here().ids) marks[at].set(i, "keep"); ahead(); }); },
    // `spared(id)`: one never marked to go but by hand
    best(spared = () => false) {
      const { ids, best } = here();
      if (!ids.includes(best)) return;
      step(() => { for (const i of ids) marks[at].set(i, i === best || spared(i) ? "keep" : "go"); ahead(); });
    },
    // decided another time: nothing of this group goes
    later() { step(() => { marks[at].clear(); ahead(); }); },
    // a press on one, in any group: it goes, or it does not
    turn(id, n = at) {
      const was = { at, slots: [...slots], focus, over, of: n, marks: new Map(marks[n]) };
      back.push(was);
      marks[n].set(id, marks[n].get(id) === "go" ? "keep" : "go");
    },
    // all photos of these groups go, or none does: one step
    turnAll(which, go) {
      back.push({ at, slots: [...slots], focus, over, marks: new Map(marks[at]), more: which.map((n) => [n, new Map(marks[n])]) });
      for (const n of which) for (const id of groups[n].ids) marks[n].set(id, go ? "go" : "keep");
    },
    undo() {
      const was = back.pop();
      if (!was) return false;
      for (const [n, m] of was.more ?? []) marks[n] = m;
      marks[was.of ?? was.at] = was.marks;
      ({ at, slots, focus, over } = was);
      // as many as are shown now, whatever was then
      if (slots.length !== Math.min(shows, here().ids.length)) { const f = slots[focus]; api.show(shows, f); }
      return true;
    },
    look(slot) { if (slot >= 0 && slot < slots.length) focus = slot; },
    // to this one, where it is or in the place looked at
    to(id) {
      const there = slots.indexOf(id);
      if (there >= 0) focus = there; else if (here().ids.includes(id)) slots[focus] = id;
    },
    // one on or back in the group; past its end, the next group or the one before
    move(way) {
      const { ids } = here(), next = ids[ids.indexOf(slots[focus]) + way];
      if (next) { api.to(next); return true; }
      return api.go(at + way);
    },
    go(n) { if (n < 0 || n >= groups.length) return false; enter(n); return true; },
    finish() { over = true; },
    show(many, keep = slots[focus]) {
      shows = many;
      const { ids } = here(), n = Math.min(many, ids.length);
      const had = [...new Set([keep, ...slots, ...ids.slice(ids.indexOf(keep)), ...ids])].filter((id) => ids.includes(id)).slice(0, n);
      slots = ids.filter((id) => had.includes(id));
      focus = Math.max(0, slots.indexOf(keep));
    },
    // it is no longer there (in Trash, hidden or gone by now)
    drop(n, gone) {
      groups[n].ids = groups[n].ids.filter((id) => !gone.includes(id));
      for (const id of gone) marks[n].delete(id);
      back = [];
      if (n === at && groups[n].ids.length) enter(n);
    },
    // those that may be looked at next, the likeliest first
    next() {
      const { ids } = here(), i = ids.indexOf(slots[focus]);
      const coming = groups[at + 1]?.ids.slice(0, shows) ?? [];
      const near = [after(slots[focus]), ids[i + 1], ids[i - 1]];
      const list = open().length <= 1 ? [...coming, ...near] : [...near, ...coming];
      return [...new Set(list)].filter((id) => id && !slots.includes(id));
    },
    going: (n) => groups[n].ids.filter((id) => marks[n].get(id) === "go"),
    // the groups something goes of
    decided: () => groups.map((_, n) => n).filter((n) => api.going(n).length),
  };
  if (groups.length) enter(0);
  return api;
}

// What an approval of these groups says to the device: every photo of each as
// it was shown, `facts` by id, and which group it is (`of`). One whose photos
// were not shown is not in it. Photos that are only looked through together
// (`loose`) are each one for itself: none goes for another. `give`: the kept
// one gets what it lacks
export function approval(choices, groups, facts, which = choices.decided(), give = false) {
  return which.filter((n) => groups[n].ids.every((id) => facts.get(id)?.stamp)).flatMap((n) => {
    const go = choices.going(n), { ids } = groups[n], shown = (id) => [id, facts.get(id).stamp];
    if (groups[n].loose) return go.map((id) => ({ of: n, all: [shown(id)], go: [id], none: true }));
    const to = give && go.length && groups[n].clean !== false ? keeper(choices, groups, n) : undefined;
    return [{ of: n, all: ids.map(shown), go, ...(go.length === ids.length ? { none: true } : {}), ...(to ? { give: to } : {}) }];
  });
}
// the one kept that stands for its group: the best, or the first
function keeper(choices, groups, n) {
  const { ids, best } = groups[n], kept = ids.filter((id) => choices.mark(id, n) !== "go");
  return kept.includes(best) ? best : kept[0];
}

// What those kept would get of those that go: how many places, captions and
// albums. By the device's own rule (core/photos/core/src/clean.rs)
export function offered(choices, groups, facts, which) {
  const out = { places: 0, captions: 0, albums: 0 };
  for (const n of which) {
    const to = facts.get(groups[n].loose ? undefined : keeper(choices, groups, n));
    if (!to) continue;
    const go = choices.going(n).map((id) => facts.get(id)).filter(Boolean);
    if (!to.place && go.some((f) => f.place)) out.places++;
    if (!to.caption && go.some((f) => f.caption)) out.captions++;
    out.albums += new Set(go.flatMap((f) => f.albums ?? []).filter((a) => !to.albums?.includes(a))).size;
  }
  return out;
}

// The space that comes free with these: an original that other photos show as
// well stays until the last of them goes (`over`: which, and how many show it)
export function freed(ids, facts) {
  const over = new Map();
  let all = 0;
  for (const id of new Set(ids)) {
    const f = facts.get(id);
    if (!f) continue;
    if (!f.over) { all += f.bytes; continue; }
    const [which, many] = f.over, n = (over.get(which) ?? 0) + 1;
    over.set(which, n);
    if (n === many) all += f.bytes;
  }
  return all;
}

// What the device says of a kind, as groups to go through: those it is less
// sure of after the others, and what is looked through in pieces a page can
// draw. One with none thought best is the person's own to say, and is in no
// approval before they did. What the person said of a group before (`was`) is carried over
const PIECE = 60;
export function arranged(sets, loose, was = new Map()) {
  const key = (ids) => ids.join();
  if (loose) return sets.flatMap((s, set) => Array.from({ length: Math.ceil(s.ids.length / PIECE) }, (_, i) => {
    const ids = s.ids.slice(i * PIECE, (i + 1) * PIECE), had = new Set(ids);
    return { ids, loose: true, least: 1, set, first: i === 0, in: true, go: was.size ? ids.filter((id) => was.get(id)) : s.go.filter((id) => had.has(id)) };
  }));
  return [...sets.filter((s) => s.sure), ...sets.filter((s) => !s.sure)].map((s) => ({ ids: s.ids, best: s.best, sure: s.sure, in: s.sure && Boolean(s.best), go: s.go, ...was.get(key(s.ids)) }));
}
// what is carried over of groups gone through so far
export function said(groups, choices) {
  if (groups[0]?.loose) return new Map(groups.flatMap((g, n) => g.ids.map((id) => [id, choices.mark(id, n) === "go"])));
  return new Map(groups.map((g, n) => [g.ids.join(), { in: g.in, go: choices.going(n) }]));
}

// The facts of photos side by side that are not the same for all of them:
// for each a list of { text, good }. `words`: how a time and a size are written
export function differences(list, sharp, words) {
  const differ = (of) => new Set(list.map((f) => JSON.stringify(of(f) ?? null))).size > 1;
  const day = differ((f) => words.day(f)), sizes = differ((f) => [f.w, f.h]), bytes = differ((f) => words.bytes(f.bytes));
  const times = differ((f) => f.taken), cameras = differ((f) => f.camera), kinds = differ((f) => f.kind), long = differ((f) => f.duration);
  const numbers = list.map((f) => sharp.get(f.id)).filter((n) => n > 0);
  const most = Math.max(0, ...numbers);
  // near the sharpest the eye sees no difference
  const clear = numbers.length > 1 && Math.min(...numbers) < 0.85 * most;
  const first = numbers.filter((n) => n >= 0.95 * most).length === 1 ? "Sharpest" : "Sharp";
  return list.map((f) => {
    const n = sharp.get(f.id), out = [];
    const say = (text, good = false) => { if (text) out.push({ text, good }); };
    if (clear && n > 0) { if (n >= 0.95 * most) say(first, true); else if (n < 0.5 * most) say("Blurred"); else if (n < 0.85 * most) say("Softer"); }
    if (times) say(day ? words.day(f) : words.clock(f));
    if (sizes && f.w) say(`${f.w} × ${f.h}`);
    if (bytes) say(words.bytes(f.bytes));
    if (long && f.duration) say(words.long(f.duration));
    if (cameras) say(f.camera);
    if (kinds) say(String(f.kind ?? "").toUpperCase());
    if (f.favourite) say("Favourite");
    if (f.edit) say("Edited");
    for (const a of (f.albums ?? []).slice(0, 2)) say(`In ${a}`);
    if (f.albums?.length > 2) say(`and ${f.albums.length - 2} more`);
    return out;
  });
}
// one that is never marked to go but by hand
export const spared = (f) => Boolean(f && (f.favourite || f.edit || f.albums?.length || f.shared));

// Photos side by side are looked at in one place: `s` times the fitted size,
// (cx, cy) the place in the middle of the box, in parts of the photo. `off`:
// how far what is there is moved in this one
export const placeOf = (v, box, pic) => ({ s: v.s, cx: (box.w / 2 - v.x) / (pic.w * v.s), cy: (box.h / 2 - v.y) / (pic.h * v.s) });
export const viewAt = (place, off, box, pic) => ({ s: place.s, x: box.w / 2 - (place.cx + off.x) * pic.w * place.s, y: box.h / 2 - (place.cy + off.y) * pic.h * place.s });

// Rows of unequal height in a long list: where each begins, and which are in
// sight of `top`..`bottom`
export function rows(heights) {
  const tops = [0];
  for (const h of heights) tops.push(tops[tops.length - 1] + h);
  const find = (y) => { let a = 0, b = heights.length; while (a < b) { const m = (a + b) >> 1; if (tops[m + 1] <= y) a = m + 1; else b = m; } return a; };
  return { tops, all: tops[heights.length], seen: (top, bottom) => [find(Math.max(0, top)), Math.min(heights.length, find(Math.max(0, bottom)) + 1)] };
}
