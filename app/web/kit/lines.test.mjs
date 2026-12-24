// Where a long list's things are: node --test app/web/kit/lines.test.mjs
import assert from "node:assert/strict";
import test from "node:test";
import { lay } from "./lines.js";

// every thing and heading in sight is among those answered, by brute force
function holds(o, step) {
  const l = lay(o), { row, gap = 0, head = 0 } = o;
  for (let top = -row; top < l.height + row; top += step) {
    const end = top + 90, r = l.between(top, end);
    assert.ok(r.from >= 0 && r.to <= l.total && r.from <= r.to);
    for (let i = 0; i < l.total; i++) {
      const { y } = l.at(i);
      if (y < end && y + row > top) assert.ok(i >= r.from && i < r.to, `${JSON.stringify(o)} at ${top}: ${i} is in sight, not in ${r.from}..${r.to}`);
    }
    l.groups.forEach((g, i) => { if (head && g.y < end && g.y + head > top) assert.ok(i >= r.gFrom && i < r.gTo, `heading ${i} at ${top}`); });
    // and not many more: what is drawn is bounded by the window, not the list
    assert.ok(r.to - r.from <= (Math.ceil(90 / (row + gap)) + 2) * (o.cols ?? 1), `${r.to - r.from} drawn`);
  }
}
test("lines, a grid, groups, an empty group and none", () => {
  holds({ counts: [57], row: 30 }, 7);
  holds({ counts: [57], cols: 4, row: 30, gap: 5 }, 7);
  holds({ counts: [3, 0, 9, 1, 0, 14], cols: 4, row: 30, gap: 5, head: 20 }, 7);
  holds({ counts: [0, 0], row: 30, head: 20 }, 7);
  assert.deepEqual(lay({ counts: [], row: 30 }).between(0, 100), { from: 0, to: 0, gFrom: 0, gTo: 0 });
  assert.equal(lay({ counts: [], row: 30 }).height, 0);
});
test("a thing's place, and the height of it all", () => {
  const l = lay({ counts: [5, 3], cols: 2, row: 10, gap: 2, head: 20 });
  assert.deepEqual(l.at(0), { y: 20, col: 0 });
  assert.deepEqual(l.at(4), { y: 44, col: 0 });
  assert.deepEqual(l.at(5), { y: 76, col: 0 });
  assert.deepEqual(l.at(7), { y: 88, col: 0 });
  assert.equal(l.height, 98);
});
