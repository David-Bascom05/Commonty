import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fromLists } from '../../app/web/status/things.js';
import { marks, STALE } from '../../app/web/status/view.js';

test('the app’s own lists become your things, a failed one said to be down', () => {
  const things = fromLists(
    { computers: [{ name: 'dev', state: 'running' }, { name: 'old', state: 'trash' }, { name: 'ci', state: 'failed', failed: 'no room' }] },
    { mine: [{ name: 'craft', state: { state: 'stopped' } }, { name: 'ark', state: { state: 'starting' } }] });
  assert.deepEqual(things.map((t) => [t.kind, t.name, t.state, t.note]), [
    ['computers', 'dev', 'working', ''], ['computers', 'ci', 'down', 'no room'], ['games', 'craft', 'off', ''], ['games', 'ark', 'slow', '']]);
  assert.deepEqual(fromLists(null, null), []);
});

test('a mark while something is down, words only for what is being used', () => {
  const row = (service, state, affected) => ({ service, state, affected, since: null, days: [] });
  const v = { at: 1000, services: [{ ...row('commonty', 'working', []), parts: [] }, row('files', 'down', ['upload']), row('mail', 'slow', ['send']), row('computers', 'working', [])] };
  assert.equal(marks(v, 'Commonty', 1000).mark, true);
  assert.equal(marks(v, 'Commonty', 1000).words, null, 'Home says nothing');
  assert.equal(marks(v, 'Games', 1000).words, null);
  assert.equal(marks(v, 'Settings', 1000).words, null);
  assert.match(marks(v, 'Files', 1000).words, /Upload/i);
  assert.match(marks(v, 'Mail', 1000).words, /slow/i);
  assert.equal(marks({ ...v, services: [row('mail', 'slow', ['send'])] }, 'Files', 1000).mark, false, 'slow alone is no mark');
  assert.deepEqual(marks(v, 'Files', 1000 + STALE + 1), { mark: false, words: null });
  assert.deepEqual(marks(null, 'Files', 1000), { mark: false, words: null });
});
