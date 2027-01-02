// The photos of a view one after another, as the viewer goes through them
// (docs/design/photos-everyday.md): the month of the one opened, and the
// month beside it read while a few are still left on that side. Nothing of
// the page or the device here: it is handed what reads them.
"use strict";

// fewer than these left on a side: the month beside it is read (`near()` says
// another number)
export const NEAR = 3;

// `first`: the photo opened, alone until the rest is read, and for good when
// it is in none of it. `months()`: [{ month }] of the view, newest first;
// `read(month)`: that month's photos; `month`: the one `first` is in. Or
// `whole()`: every photo there is to go through, as an album has. `came()`
// is told when there are more beside the one shown
export function along(first, { months, read, month, whole, near = () => undefined, came = () => {} }) {
  let list = [first], at = 0;
  let all = [], from = 0, to = 0; // the months, and those of them read: from..to
  let known = false; // the list has the one opened in its place
  let reading = null, turn = 0;

  const readMonth = async (m) => (await read(m)).map((e) => Object.assign(e, { month: m }));
  // those not in the list yet: a photo whose day was changed meanwhile would
  // stand in two months
  const fresh = (entries) => { const has = new Set(list.map((e) => e.id)); return entries.filter((e) => !has.has(e.id)); };
  async function begin() {
    const mine = ++turn, now = list[at];
    let got, i = 0, view = [];
    if (whole) got = await whole();
    else {
      view = await months();
      i = view.findIndex((m) => m.month === (now.month ?? month));
      got = i < 0 ? [] : await readMonth(view[i].month);
    }
    // gone on meanwhile, in the list as it was; or taken out of the view by
    // another device: what is shown stays, with those beside it
    const n = got.findIndex((e) => e.id === now.id);
    if (mine !== turn || list[at] !== now || n < 0) return;
    [list, at, all, from, to, known, reading] = [got, n, view, i, i, true, null];
    came();
  }
  // one month at a time, until enough are left on both sides or the view ends
  function more() {
    if (!known || whole) return Promise.resolve();
    if (reading) return reading;
    const on = (async () => {
      const mine = turn;
      for (;;) {
        const few = near() ?? NEAR;
        const before = at < few && from > 0, after = list.length - 1 - at < few && to < all.length - 1;
        if (!before && !after) return;
        const got = await readMonth(all[after ? to + 1 : from - 1].month);
        if (mine !== turn) return;
        const add = fresh(got);
        if (after) { to++; list = [...list, ...add]; } else { from--; list = [...add, ...list]; at += add.length; }
        if (add.length) came();
      }
    })().finally(() => { if (reading === on) reading = null; });
    return (reading = on);
  }

  return {
    get now() { return list[at]; },
    // the one so many places on, if there is one
    beside: (n) => list[at + n],
    // the ones beside it read; asked again by every step until they came
    begin,
    // to the one before or after; false when there is none
    step(way) {
      if (!list[at + way]) return false;
      at += way;
      return true;
    },
    more,
    // where it stands in its month, for the grid to show it; null for one
    // that is in none
    place() {
      if (!known || whole) return null;
      const m = list[at]?.month;
      let i = at;
      while (i > 0 && list[i - 1].month === m) i--;
      return list[at] ? { month: m, index: at - i } : null;
    },
    // another photo in the place of the one shown: what is beside it stays
    swap(e) { list = list.with(at, Object.assign(e, { month: list[at].month })); },
    // taken out: what follows it stands in its place, at the end the one
    // before. Answers what puts it back where it was, and goes to it
    take(e) {
      const i = list.indexOf(e);
      if (i < 0) return () => {};
      const before = list[i - 1], after = list[i + 1];
      list = list.filter((x) => x !== e);
      if (i < at || at >= list.length) at = Math.max(0, at - 1);
      return () => {
        // read again meanwhile, it may be back by itself
        const there = list.findIndex((x) => x.id === e.id);
        if (there >= 0) { at = there; return; }
        const a = list.findIndex((x) => x.id === after?.id), b = list.findIndex((x) => x.id === before?.id);
        const n = a >= 0 ? a : b >= 0 ? b + 1 : Math.min(at, list.length);
        list = [...list.slice(0, n), e, ...list.slice(n)];
        at = n;
      };
    },
  };
}
