import assert from 'node:assert/strict';
import { mkdtempSync, readFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import { test } from 'node:test';
import { local } from './local.mjs';
import { copy, look, newKey, PUBLIC, run } from './probe.mjs';
import { ORDER } from './types.js';
import worker, { forget } from './worker.js';

const URL_ = 'https://status.example';
const well = () => new Response(JSON.stringify({ beats: [] }), { status: 200 });

test('every service is looked at from outside, and one dead answer marks what it speaks for', async () => {
  const all = await look(async () => well());
  assert.deepEqual(all.map((s) => s.service), ORDER.filter((s) => s !== 'status'));
  assert.ok(all.every((s) => s.ok));
  const some = await look(async (url) => (url.includes('mail.') ? new Response('', { status: 503 }) : well()));
  assert.deepEqual(some.filter((s) => !s.ok).map((s) => s.service), ['mail']);
  assert.ok(PUBLIC.every(([url]) => url.startsWith('https://') && !url.includes('?')), 'nothing signed in to');
});

test('the status Worker takes a report signed by a place it knows, and no other', async () => {
  const key = newKey();
  const { env } = local({ PROBES: JSON.stringify({ github: key.public }) });
  forget();
  const fetcher = async (url, init) => (String(url).startsWith(URL_) ? worker.fetch(new Request(url, init), env) : well());
  const out = mkdtempSync(join(tmpdir(), 'copy-'));
  const good = await run({ fetcher, url: URL_, place: 'github', pem: key.private, out });
  assert.equal(good.told, 200);
  assert.match(readFileSync(join(out, 'index.html'), 'utf8'), /full status page/);
  const stranger = await run({ fetcher, url: URL_, place: 'github', pem: newKey().private });
  assert.equal(stranger.told, 403);
});

test('the plain copy says when the page cannot be reached', async () => {
  const done = await run({ fetcher: async () => { throw new Error('gone'); }, url: URL_, place: 'github', pem: newKey().private });
  assert.equal(done.reached, false);
  assert.equal(done.told, null);
  const page = copy(done.list, { at: 0, reached: false, url: URL_ });
  assert.match(page, /cannot be reached/);
  assert.match(page, /Mail: <strong>not answering/);
  assert.doesNotMatch(page, /<script/);
});
