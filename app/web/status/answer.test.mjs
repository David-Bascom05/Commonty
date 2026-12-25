import assert from 'node:assert/strict';
import { test } from 'node:test';
import { view } from './answer.js';

const DAY = 86400;
const at = 100 * DAY + 3600;
const period = (service, state, from, to = null, ops = []) => ({ service, state, ops, from, to });

test('time in no period worked, and each moment counts once as its worst', () => {
  const v = view({
    at,
    born: { website: 100 * DAY, 'sign-in': 100 * DAY, mail: 99 * DAY },
    periods: [
      period('website', 'slow', 100 * DAY, 100 * DAY + 600),
      period('sign-in', 'down', 100 * DAY + 300, 100 * DAY + 900, ['sign-in']),
      period('mail', null, at - 100),
    ],
  });
  const [commonty, mail] = v.services;
  assert.deepEqual(commonty.days.at(-1), [2700, 300, 600, 0]);
  assert.equal(commonty.days.at(-2), null, 'before it was checked');
  assert.equal(commonty.state, 'working');
  assert.deepEqual([mail.state, mail.days.at(-1)[3], mail.days.at(-2)[0]], [null, 100, DAY]);
  assert.deepEqual(v.incidents.map((i) => i.service), ['sign-in', 'website'], 'a time nobody checked is no incident');
});

test('an answer naming what no type names is refused, never read as working', () => {
  const good = { at, born: {}, periods: [] };
  assert.ok(view(good));
  for (const bad of [null, {}, { ...good, born: { boxes: 1 } }, { ...good, periods: [period('website', 'fine', 1)] }]) {
    assert.equal(view(bad), null);
  }
});
