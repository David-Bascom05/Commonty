// Where a row moved in a list lands: among the rows of its own level (a
// sub-issue shown under its parent stays with that parent's), and the list as
// it is then, painted before the app has answered. `rows` are a group's
// [id, depth], as core gives them (views.rs, folded)
"use strict";

// the end of the row at `i` and the sub-issues under it
function end(rows, i) {
  let e = i + 1;
  while (e < rows.length && rows[e][1] > rows[i][1]) e++;
  return e;
}

// the rows `id` is ordered among, itself left in when it is there
function level(rows, id, parent) {
  const p = parent ? rows.findIndex((r) => r[0] === parent) : -1;
  if (p < 0) return rows.filter((r) => r[1] === 0);
  return rows.slice(p + 1, end(rows, p)).filter((r) => r[1] === rows[p][1] + 1);
}

// `ids` let go at `at`, the place of a row in `rows` (rows.length: the end):
// the rows they fall between, { after, before }
export function landing(rows, ids, parent, at) {
  const place = new Map(rows.map((r, i) => [r[0], i]));
  const mates = level(rows, ids[0], parent).filter((r) => !ids.includes(r[0]));
  return { after: mates.filter((r) => place.get(r[0]) < at).pop()?.[0], before: mates.find((r) => place.get(r[0]) >= at)?.[0] };
}

// one row up (-1) or down (1) among its own: null at the end of them
export function nudge(rows, id, parent, by) {
  const mates = level(rows, id, parent).map((r) => r[0]);
  const to = mates.indexOf(id) + by;
  if (to < 0 || to >= mates.length) return null;
  return by < 0 ? { after: mates[to - 1], before: mates[to] } : { after: mates[to], before: mates[to + 1] };
}

// whether these rows already stand there
export function stays(rows, ids, parent, { after, before }) {
  const mates = level(rows, ids[0], parent).map((r) => r[0]);
  const i = mates.indexOf(ids[0]);
  return i >= 0 && ids.every((id, n) => mates[i + n] === id) && mates[i - 1] === after && mates[i + ids.length] === before;
}

// `ids` taken out of `groups` and put in `to`, in place. In their own group
// their sub-issues go with them; in another these stay behind
export function moved(groups, to, ids, { after, before } = {}) {
  const taken = [];
  for (const id of ids) {
    for (const g of groups) {
      const i = g.rows.findIndex((r) => r[0] === id);
      if (i < 0) continue;
      const e = end(g.rows, i), d = g.rows[i][1];
      if (g === to) taken.push(...g.rows.splice(i, e - i).map((r) => [r[0], r[1] - d]));
      else {
        for (let k = i + 1; k < e; k++) g.rows[k] = [g.rows[k][0], g.rows[k][1] - 1];
        g.rows.splice(i, 1);
        g.count--;
        to.count++;
        taken.push([id, 0]);
      }
    }
  }
  const b = before ? to.rows.findIndex((r) => r[0] === before) : -1;
  const a = after ? to.rows.findIndex((r) => r[0] === after) : -1;
  const depth = b >= 0 ? to.rows[b][1] : a >= 0 ? to.rows[a][1] : 0;
  to.rows.splice(b >= 0 ? b : a >= 0 ? end(to.rows, a) : to.rows.length, 0, ...taken.map((r) => [r[0], r[1] + depth]));
}

// the same move in the board of the same groups, in place: `ids` to its column
// `key`, before the one they stand before in the list's `rows` as it is now. In
// each lane they were in, and not taken out of another column with `many`
export function movedCards(board, key, ids, rows, many = false) {
  const ci = board.columns.findIndex((c) => c.key === key);
  if (ci < 0) return;
  const last = rows.findIndex((r) => r[0] === ids[ids.length - 1]);
  const under = rows.slice(last + 1).filter((r) => r[1] === rows[last]?.[1] && !ids.includes(r[0])).map((r) => r[0]);
  const from = new Map();
  for (const [, , cells] of board.lanes) {
    const mine = ids.filter((id) => cells.some((c) => c.includes(id)));
    if (!mine.length) continue;
    cells.forEach((c, i) => {
      if (many && i !== ci) return;
      for (const id of mine) { const at = c.indexOf(id); if (at >= 0) { c.splice(at, 1); from.set(id, i); } }
    });
    const next = under.find((id) => cells[ci].includes(id));
    cells[ci].splice(next ? cells[ci].indexOf(next) : cells[ci].length, 0, ...mine);
  }
  for (const i of from.values()) { board.columns[i].count--; board.columns[ci].count++; }
  for (const c of board.columns) c.over = Boolean(c.wip && c.count > c.wip);
}
