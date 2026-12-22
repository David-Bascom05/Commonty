import assert from 'node:assert/strict';
import { test } from 'node:test';
import { fromLists } from '../../app/web/status/things.js';
import { marks, STALE, unreadable } from '../../app/web/status/view.js';
import { problemOf } from '../../app/web/status/problem.js';
import { empty, publicView, tick } from './core.js';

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

test('what the collector publishes is what the app reads, and a refusal says which part', () => {
  const state = empty();
  const kept = { incidents: [], errors: [], notices: [] };
  const beat = (service, errors = []) => ({ service, at: 1000, seq: 1000000, errors });
  tick(state, { users: { beats: [beat('sign-in', [{ error: { kind: 'failing', of: 'sign-in' }, since: 990 }])] } }, kept, 1000);
  const v = JSON.parse(JSON.stringify(publicView(state, kept, 1000)));
  assert.equal(unreadable(v), null);
  assert.equal(unreadable({ ...v, incidents: [{ ...v.incidents[0], service: 'boxes' }] }), 'an incident of boxes');
  assert.equal(unreadable({ ...v, services: [{ ...v.services[1], state: 'fine' }] }), `the row of ${v.services[1].service}`);
  assert.equal(unreadable(null), 'not a status answer');
  assert.equal(problemOf('offline: timed out'), 'offline');
  assert.equal(problemOf('refused: not an answer'), 'refused');
  assert.equal(problemOf(new TypeError('x is not a function')), 'fault');
});
