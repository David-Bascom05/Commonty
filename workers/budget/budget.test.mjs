// The daily budget (docs/internal/cloudflare-budget.md): a synthetic day of
// 100 members and 40 boxes in active use must leave every free limit at
// least twice the room it needs, so usage cannot creep back.
import assert from 'node:assert/strict';
import test from 'node:test';
import { existsSync, readFileSync } from 'node:fs';
import { dirname, join } from 'node:path';
import { fileURLToPath } from 'node:url';
import { CAPS, FREE, HEADROOM, PENDING, rates, relayCaps, relayWorstDay, shares, sources, totals, withTargets } from './budget.mjs';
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

// 2026-12-09: the controller alone wrote 96,000 rows by 13:00 with one
// member and three boxes, while this budget counted it two rows an alarm.
// Its rows are now each operation's measured cost (cost.rs, checked by
// tests/scheduling.rs controller_rows_written_a_day) at the rates above.
test('the controller writes rows only for what changed: a fifth of the free plan at most', () => {
  const list = withTargets(sources(100, 40, unit, r), 100, 40, r).filter((s) => s.name.startsWith('controller:') || s.name.startsWith('CI:'));
  const rows = list.reduce((n, s) => n + s.writes, 0);
  assert.ok(rows <= FREE.rowsWritten / 5, `controller ${Math.round(rows)} rows written a day\n${table(list)}`);
  // a report and a client request that change nothing write nothing
  assert.equal(r.rowsReport, 0);
  assert.equal(r.rowsClient, 0);
});

test('what is still over is named, and comes off the list once fixed', () => {
  const list = sources(100, 40, unit, r);
  for (const [name, target] of Object.entries(PENDING)) {
    const s = list.find((x) => x.name === name);
    assert.ok(s, `${name}: no such source`);
    const t = target(100, 40, r);
    const over = ['workers', 'objects', 'reads', 'writes'].some((k) => s[k] > t[k] * 1.0001);
    assert.ok(over, `${name} now meets its target: take it off PENDING (budget.mjs) so its own rates count`);
  }
});

// 2026-12-20: one box of a new release, its reach book empty, sent every
// repair request through the relay: 144,295 Durable Object requests in an
// hour, the free plan out until midnight. Now every node and every box's
// mailbox has a hard cap; a whole fleet on a bad release, every box and
// every device sending all it may all day, on top of the normal day, stays
// under both limits with a tenth to spare, and unlock with it
test('a whole fleet at its relay caps all day stays under the Worker and object limits', () => {
  const c = relayCaps();
  const normal = totals(withTargets(sources(100, 40, unit, r), 100, 40));
  const worst = relayWorstDay(100, 40, c);
  const share = (n, limit) => n / FREE[limit];
  assert.ok(share(normal.workerRequests + worst.workers, 'workerRequests') <= 0.9,
    `Worker requests: normal ${Math.round(normal.workerRequests)} + relay ${worst.workers}`);
  assert.ok(share(normal.objectRequests + worst.objects, 'objectRequests') <= 0.9,
    `object requests: normal ${Math.round(normal.objectRequests)} + relay ${worst.objects}`);
  // the Worker holds every sender a little above what nodes hold themselves
  // to, so an honest node is never refused there
  for (const node of [c.box, c.device]) {
    assert.ok(c.from.minute >= node.minute && c.from.day >= node.day, JSON.stringify({ node, from: c.from }));
  }
  assert.ok(c.fromQuiet.minute >= c.quiet.minute && c.fromQuiet.day >= c.quiet.day);
  // a box of 0.46 has a cap of its own, as a refusal is a lost piece to it:
  // three such boxes, the fleet there is while they are updated, spend at
  // most a third of the plan's day (RELAY_ALL_KNOW ends it)
  for (const limit of ['workerRequests', 'objectRequests']) assert.ok(share(3 * c.old.day, limit) <= 1 / 3, limit);
  // quiet is quieter
  assert.ok(c.quiet.day < Math.min(c.box.day, c.device.day) && c.mailboxQuiet.day < c.mailbox.day);
  // the incident's hour, at the caps: one box's relay a day is its cap
  assert.ok(c.box.day <= 144_295 / 500, 'a box\'s day is under a five-hundredth of the incident\'s hour');
});

// Unlock is never starved: past the quiet share every box and app goes
// quiet, and what is left of the day is many times what unlock needs at
// 250 members; the unlock Worker has no object and reads no quiet word
test('unlock keeps its share of the day whatever else runs', () => {
  const c = relayCaps();
  const unlock = sources(250, 100, unit, r).find((s) => s.name.startsWith('unlock:'));
  assert.ok(unlock && unlock.objects === 0, 'unlock asks no Durable Object');
  const reserve = (1 - c.quietAt) * FREE.workerRequests;
  assert.ok(reserve >= 10 * unlock.workers, `reserve ${reserve}, unlock ${unlock.workers} a day`);
  const here = dirname(fileURLToPath(import.meta.url));
  const root = process.env.REPO ?? join(here, '..', '..');
  const code = readFileSync(join(root, 'workers/unlock/worker.js'), 'utf8');
  assert.ok(!/quiet|relayTake|budgetRefusal/i.test(code), 'unlock gates nothing on the budget');
});

// Every path that can reach a Durable Object has a stated cap, here and in
// docs/internal/cloudflare-budget.md
test('every path that reaches a Durable Object has a stated cap', () => {
  const list = sources(100, 40, unit, r);
  for (const s of list.filter((x) => x.objects > 0)) {
    assert.ok(CAPS[s.name], `${s.name}: ${Math.round(s.objects)} object requests a day and no cap in CAPS (budget.mjs)`);
  }
  for (const name of Object.keys(CAPS)) assert.ok(list.some((s) => s.name === name), `CAPS names no source: ${name}`);
  const here = dirname(fileURLToPath(import.meta.url));
  const doc = join(process.env.REPO ?? join(here, '..', '..'), 'docs/internal/cloudflare-budget.md');
  if (existsSync(doc)) {
    const text = readFileSync(doc, 'utf8');
    for (const name of Object.keys(CAPS)) assert.ok(text.includes(name), `the budget page has no cap for: ${name}`);
  }
});
