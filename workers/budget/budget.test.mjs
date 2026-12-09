// The daily budget (docs/internal/cloudflare-budget.md): a synthetic day of
// 100 members and 40 boxes in active use must leave every free limit at
// least twice the room it needs, so usage cannot creep back.
import assert from 'node:assert/strict';
import test from 'node:test';
import { FREE, HEADROOM, PENDING, rates, shares, sources, totals, withTargets } from './budget.mjs';
import { measure } from './measure.mjs';

const r = rates();
const unit = await measure({ heartbeat: r.heartbeat });
const pct = (x) => `${(x * 100).toFixed(1)}%`;
const table = (list) => list.map((s) => `${s.name}: ${Math.round(s.workers)} Worker, ${Math.round(s.objects)} object requests, ${Math.round(s.writes)} rows written`).join('\n');

test('a box\'s day of alerts costs what the budget says', () => {
  // a report every heartbeat and the silence alarm: one request each, and a
  // row or two; nothing rewritten that did not change
  const day = 86400 / r.heartbeat;
  assert.ok(unit.alertsBoxDay.workers <= day + 1, JSON.stringify(unit.alertsBoxDay));
  assert.ok(unit.alertsBoxDay.objects <= 1.6 * day, JSON.stringify(unit.alertsBoxDay));
  assert.ok(unit.alertsBoxDay.writes <= 1.6 * day, JSON.stringify(unit.alertsBoxDay));
});

test('a mail account costs one object request a round beyond the Worker, not two', () => {
  assert.ok(unit.mailIdleDay(3600).objects <= unit.mailIdleDay(3600).workers * 1.01, JSON.stringify(unit.mailIdleDay(3600)));
});

test('100 members and 40 boxes leave twice the room under every free limit', () => {
  const list = withTargets(sources(100, 40, unit, r), 100, 40);
  const s = shares(totals(list));
  for (const [limit, share] of Object.entries(s)) {
    assert.ok(share <= 1 / HEADROOM, `${limit}: ${pct(share)} of ${FREE[limit]} a day, more than 1/${HEADROOM}\n${table(list)}`);
  }
});

test('what is still over is named, and comes off the list once fixed', () => {
  const list = sources(100, 40, unit, r);
  for (const [name, target] of Object.entries(PENDING)) {
    const s = list.find((x) => x.name === name);
    assert.ok(s, `${name}: no such source`);
    const t = target(100, 40);
    const over = ['workers', 'objects', 'reads', 'writes'].some((k) => s[k] > t[k] * 1.0001);
    assert.ok(over, `${name} now meets its target: take it off PENDING (budget.mjs) so its own rates count`);
  }
});
