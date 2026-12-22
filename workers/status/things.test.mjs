import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fromLists } from '../../app/web/status/things.js';

test('the app’s own lists become your things, a failed one said to be down', () => {
  const things = fromLists(
    { computers: [{ name: 'dev', state: 'running' }, { name: 'old', state: 'trash' }, { name: 'ci', state: 'failed', failed: 'no room' }] },
    { mine: [{ name: 'craft', state: { state: 'stopped' } }, { name: 'ark', state: { state: 'starting' } }] });
  assert.deepEqual(things.map((t) => [t.kind, t.name, t.state, t.note]), [
    ['computers', 'dev', 'working', ''], ['computers', 'ci', 'down', 'no room'], ['games', 'craft', 'off', ''], ['games', 'ark', 'slow', '']]);
  assert.deepEqual(fromLists(null, null), []);
});
