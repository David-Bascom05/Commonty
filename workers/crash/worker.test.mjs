import assert from 'node:assert/strict';
import { execFileSync } from 'node:child_process';
import { mkdtempSync, readFileSync, writeFileSync } from 'node:fs';
import { tmpdir } from 'node:os';
import { join } from 'node:path';
import test from 'node:test';
import { local } from './local.mjs';
import worker, { KEEP_DAYS, MOST_A_DAY, MOST_BYTES, MOST_LISTED } from './worker.js';

// the reports the app's own check takes and refuses (app/core/src/crash.rs)
const fixture = JSON.parse(readFileSync(new URL('../../app/core/src/crash_fixture.json', import.meta.url), 'utf8'));
const good = fixture.good[0];

const dir = mkdtempSync(join(tmpdir(), 'crash-'));
function sshKey(name) {
  const file = join(dir, name);
  execFileSync('ssh-keygen', ['-q', '-t', 'ed25519', '-N', '', '-f', file]);
  let n = 0;
  return {
    public: readFileSync(`${file}.pub`, 'utf8').trim(),
    sign(message, namespace = 'commonty-crash') {
      n += 1;
      const path = join(dir, `${name}-${n}`);
      writeFileSync(path, message);
      execFileSync('ssh-keygen', ['-q', '-Y', 'sign', '-n', namespace, '-f', file, path]);
      return readFileSync(`${path}.sig`, 'utf8');
    },
  };
}
const admin = sshKey('admin');
const stranger = sshKey('stranger');

// time the test moves by hand
let clock = Date.UTC(2026, 11, 19, 15, 0, 0);
Date.now = () => clock;
const DAY = 24 * 60 * 60 * 1000;

function service() {
  const cf = local({ ADMIN_KEYS: admin.public });
  const send = async (body, headers = {}) => {
    const r = await worker.fetch(new Request('https://crash.commonty.org/report', {
      method: 'POST', headers: { 'content-type': 'application/json', ...headers }, body: typeof body === 'string' ? body : JSON.stringify(body),
    }), cf.env);
    return [r.status, await r.text()];
  };
  const list = async (key = admin, { at = Math.floor(clock / 1000), action = 'list', namespace, day } = {}) => {
    const message = JSON.stringify({ action, at, ...(day !== undefined ? { day } : {}) });
    const r = await worker.fetch(new Request('https://crash.commonty.org/api/admin', {
      method: 'POST', body: JSON.stringify({ message, signature: key.sign(message, namespace) }),
    }), cf.env);
    return [r.status, r.status === 200 ? await r.json() : await r.text()];
  };
  return { ...cf, send, list };
}

test('a report is kept with its day, the same one counted', async () => {
  const s = service();
  assert.deepEqual(await s.send(good), [200, 'ok']);
  assert.deepEqual(await s.send(good), [200, 'ok']);
  assert.deepEqual(await s.send(fixture.good[1]), [200, 'ok']);
  const [status, got] = await s.list();
  assert.equal(status, 200);
  assert.equal(got.length, 2);
  const one = got.find((g) => g.report.kind === 'panic');
  assert.deepEqual(one, { day: '2026-12-19', count: 2, report: good });
});

test('every report the app takes is taken, every one it refuses is refused', async () => {
  const s = service();
  for (const r of fixture.good) assert.equal((await s.send(r))[0], 200, JSON.stringify(r));
  for (const { why, report } of fixture.bad) assert.equal((await s.send(report))[0], 400, why);
});

test('nothing but a report, and not too much of one', async () => {
  const s = service();
  assert.equal((await s.send('not json'))[0], 400);
  assert.equal((await s.send('[1]'))[0], 400);
  assert.equal((await s.send({ ...good, message: 'x'.repeat(MOST_BYTES) }))[0], 413);
  assert.equal((await s.send(' '.repeat(MOST_BYTES + 1)))[0], 413);
  const get = await worker.fetch(new Request('https://crash.commonty.org/report'), s.env);
  assert.equal(get.status, 405);
  const elsewhere = await worker.fetch(new Request('https://crash.commonty.org/', { method: 'POST', body: '{}' }), s.env);
  assert.equal(elsewhere.status, 404);
  assert.equal(s.stored(), '[]', 'nothing refused is kept');
});

// David: IP addresses are never stored anywhere
test('where a report came from is never read, kept or logged', async () => {
  const ip = '203.0.113.77';
  const ip6 = '2001:db8::7';
  const s = service();
  const said = [];
  const consoleWas = { ...console };
  for (const k of ['log', 'info', 'warn', 'error', 'debug', 'trace']) console[k] = (...a) => said.push(a);
  const readHeaders = [];
  let cfRead = false;
  try {
    const request = new Request('https://crash.commonty.org/report', {
      method: 'POST',
      headers: {
        'content-type': 'application/json', 'cf-connecting-ip': ip, 'cf-connecting-ipv6': ip6, 'x-forwarded-for': `${ip}, 10.0.0.1`,
        'x-real-ip': ip, 'true-client-ip': ip, 'cf-ipcountry': 'PT', 'cf-ray': '8f00000000000000-LIS',
      },
      body: JSON.stringify(good),
    });
    // what Cloudflare adds to a request, watched
    Object.defineProperty(request, 'cf', { get() { cfRead = true; return { asn: 64500, city: 'Lisbon', clientTcpRtt: 9, latitude: '38.7', longitude: '-9.1' }; } });
    const get = request.headers.get.bind(request.headers);
    request.headers.get = (name) => { readHeaders.push(name.toLowerCase()); return get(name); };
    const r = await worker.fetch(request, s.env);
    assert.equal(r.status, 200);
    // the admin's own request is no different
    await s.list();
  } finally {
    Object.assign(console, consoleWas);
  }
  assert.equal(cfRead, false, 'request.cf is never read');
  assert.deepEqual(readHeaders, [], 'no header is read');
  assert.deepEqual(said, [], 'nothing is logged');
  const stored = s.stored();
  for (const t of [ip, ip6, '64500', 'Lisbon', 'PT', '8f00000000000000', '38.7']) assert.ok(!stored.includes(t), `${t} kept`);
  // and the code names none of it, so no later change slips one in unseen
  const source = readFileSync(new URL('./worker.js', import.meta.url), 'utf8')
    .split('\n').filter((l) => !l.trim().startsWith('//')).join('\n');
  for (const name of ['connecting-ip', 'forwarded', 'real-ip', 'client-ip', '.cf', 'headers', 'console', 'cf-ray']) {
    assert.ok(!source.toLowerCase().includes(name), `the Worker's code names ${name}`);
  }
});

test('the deploy turns the Worker\'s logs off', () => {
  const deploy = readFileSync(new URL('./deploy.sh', import.meta.url), 'utf8');
  assert.match(deploy, /"observability":\s*\{\s*"enabled":\s*false\s*\}/i);
  assert.match(deploy, /"logpush":\s*false/i);
  assert.ok(!deploy.includes('tail_consumers'));
});

test('a report is deleted before it is 90 days old', async () => {
  const s = service();
  const start = clock;
  try {
    // late in its day: the longest any report waits for midnight
    clock = Date.UTC(2026, 11, 19, 23, 59, 0);
    await s.send(good);
    assert.ok(s.alarmAt() > clock, 'a purge is set');
    for (let d = 1; d < KEEP_DAYS; d += 1) {
      clock = Date.UTC(2026, 11, 20 + d - 1, 0, 0, 30);
      await s.ring();
      assert.equal((await s.list())[1].length, 1, `kept on day ${d}`);
    }
    clock = Date.UTC(2026, 11, 19 + KEEP_DAYS, 0, 0, 30);
    await s.ring();
    assert.equal(s.stored(), '[]', 'gone, its count too');
    const age = (clock - Date.UTC(2026, 11, 19, 23, 59, 0)) / DAY;
    assert.ok(age < 90, `kept ${age} days`);
    assert.equal(s.alarmAt(), null, 'nothing left: no purge set');
  } finally {
    clock = start;
  }
});

test('the list itself never shows one older', async () => {
  const s = service();
  const start = clock;
  try {
    await s.send(good);
    // a purge that never rang
    clock += KEEP_DAYS * DAY;
    assert.deepEqual((await s.list())[1], []);
  } finally {
    clock = start;
  }
});

test('at most so many a day', async () => {
  const s = service();
  const start = clock;
  try {
    for (let i = 0; i < MOST_A_DAY; i += 1) {
      assert.equal((await s.send({ ...good, message: `index ${i}` }))[0], 200);
    }
    assert.equal((await s.send(good))[0], 429);
    clock += DAY;
    assert.equal((await s.send(good))[0], 200, 'the next day takes again');
  } finally {
    clock = start;
  }
});

test('only an admin reads them', async () => {
  const s = service();
  await s.send(good);
  assert.equal((await s.list(stranger))[0], 403);
  assert.equal((await s.list(admin, { namespace: 'commonty-alerts' }))[0], 403, 'signed for another service');
  assert.equal((await s.list(admin, { at: Math.floor(clock / 1000) - 3600 }))[0], 403, 'stale');
  assert.equal((await s.list(admin, { action: 'delete' }))[0], 400);
  const r = await worker.fetch(new Request('https://crash.commonty.org/api/admin', { method: 'POST', body: '{"message":"{}","signature":"x"}' }), s.env);
  assert.equal(r.status, 403);
  assert.equal((await s.list())[0], 200);
});

// a list is read a page at a time and answers with at most MOST_LISTED;
// one day's alone when asked; and a purge deletes only the days gone,
// however many reports are kept
test('a list is bounded, and a day can be asked for', async () => {
  const s = service();
  const start = clock;
  let made = 0;
  for (let d = 0; d < 3; d++) {
    for (let i = 0; i < 900; i++) {
      const r = { ...good, message: `${good.message.slice(0, 400)} ${d} ${i}` };
      assert.equal((await s.send(r))[0], 200);
      made++;
    }
    clock += DAY;
  }
  const [status, all] = await s.list();
  assert.equal(status, 200);
  assert.equal(all.length, Math.min(made, MOST_LISTED));
  const first = all[0].day;
  const [, one] = await s.list(admin, { day: first });
  assert.equal(one.length, 900);
  assert.ok(one.every((k) => k.day === first));
  assert.equal((await s.list(admin, { day: '2026-12-19x' }))[0], 400);
  assert.equal((await s.list(admin, { day: '../x' }))[0], 400);
  clock = start;
});
